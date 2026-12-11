//! 在两个新 ASID 下，让两个线程从相同虚拟地址读取各自的页。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CapData, CapRights, ObjectType, TcbConfig, VmAttributes};
use moana_std::moa::align::align_down;
use moana_std::moa::sizes::Sizes;
use moana_std::section;
use qsupport::{Setup, boot_info};

const DATA: u64 = u64::SZ_32M;
const STACK: u64 = u64::SZ_16M;

#[moana_std::main]
fn main() {
    // SAFETY: 配置和启动两个受控线程，所有映射均由根线程保活。
    let (first, second) = unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!("CPU{}  {DATA:#x} -> {first:#x}, {second:#x}", qruntime::cpuid());
        qruntime::println!("vm_asid: PASS");
    });
}

unsafe fn demonstrate() -> (u64, u64) {
    // SAFETY: 两个线程只访问映射的入口、独占栈和数据页。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let pool = setup.object(ObjectType::AsidPool, 0);
        cap::asid_control_configure_pool(Cap::from(InitialCap::AsidControl.value()), pool)
            .expect("configure ASID pool");

        let done = setup.object(ObjectType::Notification, 0);
        let entry = worker_address();
        let code = align_down(entry, u64::SZ_4K);
        let text = section::text_start() as u64;
        let code_slot = setup.info.image_frames.start + (code - text) / u64::SZ_4K;

        let mut results = [0; 2];
        for (index, (value, result)) in [0x1122, 0x3344].iter().zip(&mut results).enumerate() {
            let space = setup.object(ObjectType::VSpace, 0);
            cap::asid_pool_assign(pool, space).expect("assign ASID");
            let copy = setup.slots(1);
            cap::cnode_copy(&setup.path(copy), &setup.path(code_slot), CapRights::READ)
                .expect("copy image text frame");
            setup.map(Cap::from(copy), space, code, CapRights::READ, VmAttributes::DEFAULT);
            let stack = setup.object(ObjectType::Page4K, 0);
            let rw = CapRights::READ | CapRights::WRITE;
            setup.map(stack, space, STACK, rw, VmAttributes::UXN);

            let local = DATA + index as u64 * u64::SZ_4K;
            let frame = setup.page(local);
            let alias = setup.slots(1);
            cap::cnode_copy(&setup.path(alias), &setup.path(frame.value()), rw).expect("copy data");
            setup.map(Cap::from(alias), space, DATA, rw, VmAttributes::UXN);
            let data = ptr::with_exposed_provenance_mut::<u64>(usize::try_from(local).unwrap());
            data.write_volatile(*value);
            data.add(1).write_volatile(0);
            data.add(2).write_volatile(done.value());

            let worker = setup.object(ObjectType::Tcb, 0);
            cap::tcb_configure(worker, &TcbConfig {
                cnode: setup.root.root,
                cnode_data: CapData::from(0),
                vspace: space,
                ipc_buffer: 0,
                buffer_frame: Cap::from(InitialCap::IpcBufferFrame.value()),
                pc: entry,
                sp: STACK + u64::SZ_4K,
                arg0: DATA,
            })
            .expect("configure isolated worker");
            setup.bind_timeslice(worker);
            cap::tcb_resume(worker).expect("start isolated worker");
            cap::wait(done);
            *result = data.add(1).read_volatile();
            assert_eq!(*result, *value);
            cap::tcb_suspend(worker).expect("stop isolated worker");
        }
        (results[0], results[1])
    }
}

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
core::arch::global_asm!(
    ".pushsection .text.vm_asid_worker, \"ax\"",
    ".p2align 5",
    "isolated_worker:",
    "ldr x1, [x0]",
    "str x1, [x0, #8]",
    "ldr x0, [x0, #16]",
    "mov x1, xzr",
    "mov x8, #{send}",
    "svc #0",
    "1: b 1b",
    ".popsection",
    send = const moa_uapi::Syscall::Send.value(),
);

fn worker_address() -> u64 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            unsafe extern "C" {
                fn isolated_worker();
            }

            isolated_worker as *const () as u64
        }
        _ => { unreachable!() }
    }
}
