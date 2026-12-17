//! 演示给两个线程分别绑定 FP 上下文，通过 IPC buffer 写入 Q16。
//!
//! 两个线程交替运行，分别修改两个 lane，解绑后从内核读回现场。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::cell::UnsafeCell;
use core::{array, ptr};

use moana_std::cap::{self, Cap, FpContext, Notification, ObjectType};
use moana_std::ipc::{self, IpcBuffer};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

const STACK: u64 = u64::SZ_16M;
const Q16: usize = 16 * 2;

struct WorkerArgs {
    observed: UnsafeCell<[u64; 4]>,
    done: Cap<Notification>,
    gate: Cap<Notification>,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: 根任务独占本示例建立的对象。
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: 参数及栈在工作线程挂起前保活，按每条通知划分结果的读写阶段。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let done = setup.object(ObjectType::Notification, 0);
        let mut workers = [(Cap::from(0), Cap::from(0)); 2];
        let args: [WorkerArgs; 2] = array::from_fn(|_| WorkerArgs {
            observed: UnsafeCell::new([0; 4]),
            done,
            gate: setup.object(ObjectType::Notification, 0),
        });

        qruntime::println!(
            "CPU{}: Give each worker its own Q16 (two 64-bit lanes)",
            qruntime::cpuid()
        );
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
            // 通过根线程的 IPC buffer 给每个线程写入不同的 Q16 初值。
            let ipc = IpcBuffer::from_ptr(ipc::ipc_buffer());
            ipc.set_mr(Q16, low);
            ipc.set_mr(Q16 + 1, high);
            cap::fp_context_write_registers(*fp, Q16 as u64, 2).expect("seed SIMD lanes");

            qruntime::println!("  Start worker {} with Q16 [{low:#x}, {high:#x}]", index + 1);
            cap::tcb_resume(*worker).expect("run FP worker");
            cap::wait(args[index].done);
            assert_eq!(lane(&args[index], 0), low);
            assert_eq!(lane(&args[index], 1), high);
        }
        // 逐个放行等待中的线程，确认内核恢复了它之前修改的两个 lane。
        for (index, (worker, fp)) in workers.iter().enumerate() {
            cap::signal(args[index].gate);
            cap::wait(args[index].done);
            cap::tcb_suspend(*worker).expect("stop FP worker");
            let low = (index as u64 + 1) * 0x100 + 1;
            let high = low + 32;
            assert_eq!(lane(&args[index], 2), low);
            assert_eq!(lane(&args[index], 3), high);
            cap::fp_context_unbind(*fp).expect("unbind FP and preserve registers");
            assert_saved(*fp, low, high);
            qruntime::println!(
                "  Resume worker {}: saved Q16 [{low:#x}, {high:#x}] after incrementing both lanes",
                index + 1
            );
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
            unsafe fn run(arg: usize) -> ! {
                // SAFETY: 参数持续有效，工作线程通过通知交接 Q16 输出的访问权。
                unsafe {
                    let args = &*ptr::with_exposed_provenance::<WorkerArgs>(arg);
                    let observed = args.observed.get();
                    core::arch::asm!(
                        "str q16, [{observed}]",
                        "fmov {lo}, d16",
                        "umov {hi}, v16.d[1]",
                        "add {lo}, {lo}, #1",
                        "add {hi}, {hi}, #1",
                        "ins v16.d[0], {lo}",
                        "ins v16.d[1], {hi}",
                        observed = in(reg) observed,
                        lo = out(reg) _,
                        hi = out(reg) _,
                        out("v16") _,
                        options(nostack, preserves_flags),
                    );

                    // 内联的通知操作只使用通用寄存器，Q16 保持为线程的现场。
                    cap::signal(args.done);
                    cap::wait(args.gate);
                    core::arch::asm!(
                        "str q16, [{observed}, #16]",
                        observed = in(reg) observed,
                        options(nostack, preserves_flags),
                    );
                    cap::signal(args.done);
                }
                qsupport::park();
            }
            run as *const () as u64
        },
        _ => {
            unreachable!()
        },
    }
}
