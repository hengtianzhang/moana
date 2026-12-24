//! Transfer messages longer than four words.
//!
//! MR0–MR3 travel in registers. The kernel copies the remaining words between the threads' IPC
//! buffers, starting at MR4.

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
    // SAFETY: Each thread owns its own writable IPC buffer. Mappings and TLS are kept
    // alive by the root thread.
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
        // The worker thread stores the IPC buffer pointer in its own TLS.
        let image = TlsImage::current();
        assert!(image.size() <= usize::SZ_4K && image.align() <= usize::SZ_4K);
        let tp = image.init(ptr::with_exposed_provenance_mut(TLS));
        let root_buffer = ipc::ipc_buffer();
        assert_eq!(root_buffer, setup.info.ipc_buffer);
        IpcBuffer::from_ptr(root_buffer).set_mr(TP, tp.addr() as u64);
        cap::tcb_write_registers(tcb, WriteRegistersFlags::empty(), TP as u64, 1)
            .expect("install worker TLS");
        cap::tcb_resume(tcb).expect("run sender");

        // The call only returns MR0–MR3. All other message words are read from
        // the root thread's buffer.
        let (_, info, first, second, third, fourth) = ipc::recv4(endpoint.into());
        assert_eq!(info, MessageInfo::new(LABEL, WORDS as u64));
        // Save received data, suspend the thread and print after releasing the IPC buffer borrow.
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
    // SAFETY: The root thread has installed TLS and the corresponding IPC buffer for this thread.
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
