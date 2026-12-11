//! 两个线程交替运行，验证各自的 Q16 寄存器和内核保存的 FP 现场。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::cell::UnsafeCell;
use core::ptr;

use moana_std::cap::{self, Cap, FpContext, Notification, ObjectType};
use moana_std::ipc::{self, IpcBuffer};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

const STACK: u64 = u64::SZ_16M;
const Q16: usize = 16 * 2;

#[repr(C)]
struct WorkerArgs {
    observed: UnsafeCell<[u64; 4]>,
    done: Cap<Notification>,
    gate: Cap<Notification>,
}

#[moana_std::main]
fn main() {
    // SAFETY: 根任务独占两个 FP 上下文，按通知交替访问线程输出。
    unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!("CPU{}  thread_fp: PASS", qruntime::cpuid());
    });
}

unsafe fn demonstrate() {
    // SAFETY: 参数及栈在工作线程挂起前保活，按每条通知划分结果的读写阶段。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let done = setup.object(ObjectType::Notification, 0);
        let mut workers = [(Cap::from(0), Cap::from(0)); 2];
        let args: [WorkerArgs; 2] = core::array::from_fn(|_| WorkerArgs {
            observed: UnsafeCell::new([0; 4]),
            done,
            gate: setup.object(ObjectType::Notification, 0),
        });

        for (index, (worker, fp)) in workers.iter_mut().enumerate() {
            *worker = setup.object(ObjectType::Tcb, 0);
            let config = setup.thread_config(
                STACK + index as u64 * u64::SZ_4K,
                1,
                worker_address(),
                ptr::from_ref(&args[index]) as u64,
            );
            cap::tcb_configure(*worker, &config).expect("configure FP worker");
            *fp = setup.object(ObjectType::FpContext, 0);
            cap::fp_context_bind(*fp, *worker).expect("bind FP");
            setup.bind_timeslice(*worker);
            let low = (index as u64 + 1) * 0x100;
            let high = low + 32;
            let ipc = IpcBuffer::from_ptr(ipc::ipc_buffer());
            ipc.set_mr(Q16, low);
            ipc.set_mr(Q16 + 1, high);
            cap::fp_context_write_registers(*fp, Q16 as u64, 2).expect("seed SIMD lanes");

            cap::tcb_resume(*worker).expect("run FP worker");
            cap::wait(done);
            assert_eq!(lane(&args[index], 0), low);
            assert_eq!(lane(&args[index], 1), high);
        }
        for (index, (worker, fp)) in workers.iter().enumerate() {
            cap::signal(args[index].gate);
            cap::wait(done);
            cap::tcb_suspend(*worker).expect("stop FP worker");
            let low = (index as u64 + 1) * 0x100 + 1;
            let high = low + 32;
            assert_eq!(lane(&args[index], 2), low);
            assert_eq!(lane(&args[index], 3), high);
            cap::fp_context_unbind(*fp).expect("unbind FP and preserve registers");
            assert_saved(*fp, low, high);
        }
    }
}

unsafe fn lane(args: &WorkerArgs, index: usize) -> u64 {
    // SAFETY: 调用者在收到对应通知后读取已经写完的 lane。
    unsafe { args.observed.get().cast::<u64>().add(index).read_volatile() }
}

unsafe fn assert_saved(fp: Cap<FpContext>, low: u64, high: u64) {
    // SAFETY: FP 上下文已解绑，根线程独占 IPC buffer。
    unsafe {
        assert_eq!(cap::fp_context_read_registers(fp, Q16 as u64, 2).expect("read SIMD lanes"), 2);
        let ipc = IpcBuffer::from_ptr(ipc::ipc_buffer());
        assert_eq!((ipc.mr(Q16), ipc.mr(Q16 + 1)), (low, high));
    }
}

fn worker_address() -> u64 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            use moa_uapi::Syscall;

            // 工作线程用同一组汇编保存 SIMD 值并发出通知，避免调用约定改写 Q16。
            #[unsafe(naked)]
            unsafe extern "C" fn run() -> ! {
                core::arch::naked_asm!(
                    "mov x19, x0",
                    "str q16, [x19]",
                    "fmov x2, d16",
                    "umov x3, v16.d[1]",
                    "add x2, x2, #1",
                    "add x3, x3, #1",
                    "ins v16.d[0], x2",
                    "ins v16.d[1], x3",
                    "ldr x0, [x19, #{done}]",
                    "mov x1, xzr",
                    "mov x8, #{send}",
                    "svc #0",
                    "ldr x0, [x19, #{gate}]",
                    "mov x8, #{recv}",
                    "svc #0",
                    "str q16, [x19, #16]",
                    "ldr x0, [x19, #{done}]",
                    "mov x1, xzr",
                    "mov x8, #{send}",
                    "svc #0",
                    "1: b 1b",
                    done = const core::mem::offset_of!(WorkerArgs, done),
                    gate = const core::mem::offset_of!(WorkerArgs, gate),
                    send = const Syscall::Send.value(),
                    recv = const Syscall::Recv.value(),
                );
            }
            run as *const () as u64
        }
        _ => { unreachable!() }
    }
}
