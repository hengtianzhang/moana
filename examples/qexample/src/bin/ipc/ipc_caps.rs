//! 演示通过 IPC buffer 发送能力，并给接收者指定空槽。
//!
//! 同一端点的能力解包为 badge，Notification 则进入接收槽。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;

use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType};
use moana_std::ipc::{self, Endpoint, IpcBuffer, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, park};

const BUFFER: usize = usize::SZ_32M;
const SENDER_BADGE: u64 = 0x10;
const UNWRAPPED_BADGE: u64 = 0x20;
const NOTIFICATION_BADGE: u64 = 0x40;

struct Transfer {
    send: Cap<Endpoint>,
    unwrapped: Cap<Endpoint>,
    notification: Cap<Notification>,
}

#[moana_std::main]
fn main() {
    // SAFETY: 根任务独占接收槽、测试端点和 IPC buffer 配置。
    let (badge, unwrapped, delivered) = unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!(
            "CPU{}: Sender badge {badge:#x}; the transferred Endpoint unwrapped to badge {unwrapped:#x}",
            qruntime::cpuid()
        );
        qruntime::println!(
            "  The Notification arrived in the receive slot and signaled badge {delivered:#x}"
        );
    });
}

unsafe fn demonstrate() -> (u64, u64, u64) {
    // SAFETY: 每个线程使用独立缓冲区；能力接收槽由根任务保留。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let port = setup.object(ObjectType::Endpoint, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let args = Transfer {
            send: setup.badge(port, CapRights::ALL, SENDER_BADGE),
            unwrapped: setup.badge(port, CapRights::WRITE, UNWRAPPED_BADGE),
            notification: setup.badge(notification, CapRights::WRITE, NOTIFICATION_BADGE),
        };
        let dest = setup.slots(1);
        let path = setup.path(dest);
        let buffer = ipc::ipc_buffer();
        // 为接收实际能力预留一个根 CNode 槽。
        IpcBuffer::from_ptr(buffer).set_receive_path(path.root, path.index, path.depth);
        assert_eq!(IpcBuffer::from_ptr(buffer).receive_path(), (path.root, path.index, path.depth));

        let tcb = setup.object(ObjectType::Tcb, 0);
        let mut config = setup.thread_config(
            u64::SZ_16M,
            1,
            send_caps as *const () as u64,
            ptr::from_ref(&args) as u64,
        );
        config.buffer_frame = setup.page(BUFFER as u64);
        config.ipc_buffer = BUFFER as u64;
        IpcBuffer::init(ptr::with_exposed_provenance_mut(BUFFER));
        cap::tcb_configure(tcb, &config).expect("configure capability sender");
        setup.bind_timeslice(tcb);
        setup.bind_fp(tcb);
        cap::tcb_resume(tcb).expect("start sender");

        let (badge, info) = ipc::recv0(port.into());
        assert_eq!(badge.value(), SENDER_BADGE);
        assert_eq!(info, MessageInfo::received(2, 1, 2, 0));
        // 同端点能力占用一个解包项，实际派生的 Notification 才占用接收槽。
        let unwrapped = IpcBuffer::from_ptr(buffer).badge(0).value();
        assert_eq!(unwrapped, UNWRAPPED_BADGE);
        cap::signal(Cap::from(dest));
        let delivered = cap::wait(notification).value();
        assert_eq!(delivered, NOTIFICATION_BADGE);
        cap::tcb_suspend(tcb).expect("stop sender");
        (badge.value(), unwrapped, delivered)
    }
}

fn send_caps(arg: u64) -> ! {
    // SAFETY: 参数、端点和本线程的已绑定 IPC buffer 由根任务保活。
    unsafe {
        let args = &*(arg as *const Transfer);
        let buffer = IpcBuffer::from_ptr(ptr::with_exposed_provenance_mut(BUFFER));
        buffer.set_cap(0, args.unwrapped);
        buffer.set_cap(1, args.notification);
        ipc::send0(args.send.erase(), MessageInfo::with_caps(2, 2, 0));
    }
    park()
}
