//! 演示建立 ASID 池，为两个 `VSpace` 分配 ASID。
//!
//! 两个线程读取相同虚拟地址，分别得到各自物理页中的值。

#![no_std]
#![cfg_attr(not(test), no_main)]
#![cfg_attr(all(target_arch = "aarch64", target_os = "none", target_abi = ""), feature(fn_align))]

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
    qruntime::print_in_cpu_order(|| {
        // SAFETY: 根任务独占本示例建立的对象。
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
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
        // 两个隔离线程共用入口所在的物理代码页。
        let code_slot = setup.info.image_frames.start + (code - text) / u64::SZ_4K;

        qruntime::println!(
            "CPU{}: Map different pages at the same virtual address {DATA:#x}",
            qruntime::cpuid()
        );
        for (index, &value) in [0x1122, 0x3344].iter().enumerate() {
            let space = setup.object(ObjectType::VSpace, 0);
            cap::asid_pool_assign(pool, space).expect("assign ASID");
            let copy = setup.slots(1);
            cap::cnode_copy(&setup.path(copy), &setup.path(code_slot), CapRights::READ)
                .expect("copy image text frame");
            setup.map(Cap::from(copy), space, code, CapRights::READ, VmAttributes::DEFAULT);
            let stack = setup.object(ObjectType::Page4K, 0);
            let rw = CapRights::READ | CapRights::WRITE;
            setup.map(stack, space, STACK, rw, VmAttributes::UXN);

            // 根线程用不同地址初始化两帧，各隔离线程在相同地址访问自己的帧。
            let local = DATA + index as u64 * u64::SZ_4K;
            let frame = setup.page(local);
            let alias = setup.slots(1);
            cap::cnode_copy(&setup.path(alias), &setup.path(frame.value()), rw).expect("copy data");
            setup.map(Cap::from(alias), space, DATA, rw, VmAttributes::UXN);
            let data = ptr::with_exposed_provenance_mut::<u64>(usize::try_from(local).unwrap());
            data.write_volatile(value);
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
            qruntime::println!(
                "  Address space {}: mapped a page holding {value:#x}; start worker",
                index + 1
            );
            cap::tcb_resume(worker).expect("start isolated worker");
            cap::wait(done);
            let read = data.add(1).read_volatile();
            assert_eq!(read, value);
            qruntime::println!("  Worker {} read {read:#x} from {DATA:#x}", index + 1);
            cap::tcb_suspend(worker).expect("stop isolated worker");
        }
    }
}

// 隔离线程只映射入口所在的代码页，短入口按 64 字节对齐。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
#[rustc_align(64)]
unsafe fn isolated_worker(arg: usize) -> ! {
    use moana_std::moa::barrier::cpu_relax;

    let data = ptr::with_exposed_provenance_mut::<u64>(arg);
    // SAFETY: 根线程在目标地址空间映射了输入、输出和通知槽号所在的页。
    unsafe {
        data.add(1).write_volatile(data.read_volatile());
        cap::signal(Cap::from(data.add(2).read_volatile()));
    }
    loop {
        cpu_relax();
    }
}

fn worker_address() -> u64 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            isolated_worker as *const () as u64
        },
        _ => {
            unreachable!()
        },
    }
}
