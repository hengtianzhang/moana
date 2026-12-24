//! Check that two threads retain independent FP contexts.
//!
//! Initialize Q16 through the IPC buffer. Alternate between threads as each updates a lane, then
//! unbind and read back the saved contexts.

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
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Parameters and stacks are kept alive prior to worker thread suspension, with
    // read-write phases organized per notification.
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
            // Write different Q16 initial values into the IPC buffer of each thread via the root
            // thread's IPC buffer.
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
        // Grant one thread at a time from the waiting queue, verifying the kernel restored the two
        // lanes it previously modified.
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
    // SAFETY: The caller reads the lane after receiving the corresponding notification, ensuring it
    // has been fully written.
    unsafe { args.observed.get().cast::<u64>().add(index).read_volatile() }
}

unsafe fn assert_saved(fp: Cap<FpContext>, low: u64, high: u64) {
    // SAFETY: FP context has been unbound, and the root thread exclusively owns the IPC buffer.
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
                // SAFETY: Parameters remain valid. The worker thread transfers access rights to Q16
                // output via notification.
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

                    // Inline notification operations use only general-purpose registers, with Q16
                    // retained for thread context.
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
