//! 演示通过 IPC buffer 传输超过四个寄存器的消息。
//!
//! 前四个字随系统调用传入，从 MR4 开始的内容由内核在两个缓冲区间复制。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{mem, ptr};

use moana_std::cap::{self, Cap, ObjectType, UserContext, WriteRegistersFlags};
use moana_std::ipc::{self, Endpoint, IpcBuffer, MessageInfo};
use moana_std::moa::sizes::Sizes;
use moana_std::tls::TlsImage;
use qsupport::{Setup, boot_info, park};

const STACK: u64 = u64::SZ_16M;
const BUFFER: usize = usize::SZ_32M;
const TLS: usize = BUFFER + usize::SZ_4K;
const PAYLOAD: [u64; 12] = [100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111];
const WORDS: usize = PAYLOAD.len();
const LABEL: u64 = 0x102;
const TP: usize = mem::offset_of!(UserContext, tpidr_el0) / size_of::<u64>();

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(transfer);
}

fn transfer() {
    // SAFETY: 每个线程独占自己的可写 IPC buffer；映射与 TLS 均由根线程保活。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let endpoint: Cap<Endpoint> = setup.object(ObjectType::Endpoint, 0);
        let tcb = setup.object(ObjectType::Tcb, 0);
        let mut config =
            setup.thread_config(STACK, 1, send_long as *const () as u64, endpoint.value());
        config.buffer_frame = setup.page(BUFFER as u64);
        config.ipc_buffer = BUFFER as u64;
        IpcBuffer::init(ptr::with_exposed_provenance_mut(BUFFER));
        cap::tcb_configure(tcb, &config).expect("bind worker IPC buffer");
        setup.bind_timeslice(tcb);
        setup.bind_fp(tcb);

        setup.page(TLS as u64);
        // 工作线程用自己的 TLS 保存 IPC buffer 指针。
        let image = TlsImage::current();
        assert!(image.size() <= usize::SZ_4K && image.align() <= usize::SZ_4K);
        let tp = image.init(ptr::with_exposed_provenance_mut(TLS));
        let root_buffer = ipc::ipc_buffer();
        assert_eq!(root_buffer, setup.info.ipc_buffer);
        IpcBuffer::from_ptr(root_buffer).set_mr(TP, tp.addr() as u64);
        cap::tcb_write_registers(tcb, WriteRegistersFlags::empty(), TP as u64, 1)
            .expect("install worker TLS");
        cap::tcb_resume(tcb).expect("run sender");

        // 接收调用只返回 MR0–MR3，其余消息字从根线程的缓冲区读取。
        let (_, info, first, second, third, fourth) = ipc::recv4(endpoint.into());
        assert_eq!(info, MessageInfo::new(LABEL, WORDS as u64));
        // 保存实收数据，结束对 IPC buffer 的借用后再挂起线程和打印。
        let buffer = IpcBuffer::from_ptr(root_buffer);
        let mut received = [0; WORDS];
        received[..4].copy_from_slice(&[first, second, third, fourth]);
        received[4..].copy_from_slice(&buffer.msg[4..WORDS]);
        assert_eq!(received, PAYLOAD);
        cap::tcb_suspend(tcb).expect("stop sender");
        qruntime::println!("      Root received {:?}", &received);
    }
}

fn send_long(endpoint: u64) -> ! {
    // SAFETY: 根线程已安装本线程的 TLS 和对应的 IPC buffer。
    unsafe {
        let buffer = ptr::with_exposed_provenance_mut::<IpcBuffer>(BUFFER);
        ipc::set_ipc_buffer(buffer);
        assert_eq!(ipc::ipc_buffer(), buffer);
        IpcBuffer::from_ptr(buffer).msg[4..WORDS].copy_from_slice(&PAYLOAD[4..]);
        qruntime::println!("CPU{}: Worker sends  {:?}", qruntime::cpuid(), &PAYLOAD);
        ipc::send4(
            Cap::from(endpoint),
            MessageInfo::new(LABEL, WORDS as u64),
            PAYLOAD[0],
            PAYLOAD[1],
            PAYLOAD[2],
            PAYLOAD[3],
        );
    }
    park()
}
