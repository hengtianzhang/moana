//! 演示端点上的调用、接收、回复和回复后立即接收。
//!
//! 遍历请求和回复的 0–4 个寄存器字组合，并核对回复对象的使用。

#![no_std]
#![cfg_attr(not(test), no_main)]
#![feature(macro_metavar_expr_concat)]

use core::ptr;

use moana_std::cap::{self, Cap, CapRights, ObjectType};
use moana_std::ipc::{Endpoint, MessageInfo, Reply};
use moana_std::moa::sizes::Sizes;
use qsupport::{
    Setup, Worker, boot_info, exchange_registers, park, receive_registers, send_registers,
};

const REQUEST: [u64; 4] = [1, 2, 3, 4];
const RESPONSE: [u64; 4] = [11, 12, 13, 14];
const BADGE: u64 = 0x21;
const REQUEST_LABEL: u64 = 1;
const REPLY_LABEL: u64 = 2;

struct Call {
    port: Cap<Endpoint>,
    reply: Cap<Reply>,
    requested: usize,
    returned: usize,
}

#[moana_std::main]
fn main() {
    // SAFETY: 根线程独占服务端的端点、回复对象和新建线程。
    unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!(
            "CPU{}: Request words {:?}, reply words {:?}; the server saw badge {BADGE:#x}",
            qruntime::cpuid(),
            &REQUEST,
            &RESPONSE
        );
        qruntime::println!(
            "  For each 0–4 word combination, the server replied and received the next call"
        );
    });
}

unsafe fn demonstrate() {
    // SAFETY: 服务线程只在当前请求的回复对象有效时回复。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let mut args = Call {
            port: setup.object(ObjectType::Endpoint, 0),
            reply: setup.object(ObjectType::Reply, 0),
            requested: 0,
            returned: 0,
        };
        let sender = setup.badge(args.port, CapRights::ALL, BADGE);
        let mut worker = Worker::new(&mut setup, u64::SZ_16M, serve);
        for requested in 0..=4 {
            for returned in 0..=4 {
                args.requested = requested;
                args.returned = returned;
                let empty =
                    receive_registers!(try_recv_call, requested, [args.port.into(), args.reply]);
                assert_eq!(empty.badge.value(), 0);
                worker.start(ptr::from_ref(&args) as u64);
                let header = MessageInfo::new(REQUEST_LABEL, requested as u64);
                for _ in 0..3 {
                    let message = exchange_registers!(
                        call,
                        _,
                        requested,
                        returned,
                        [sender.erase(), header],
                        &REQUEST
                    );
                    message.check(0, REPLY_LABEL, &RESPONSE[..returned], returned);
                }
                cap::tcb_suspend(worker.tcb).expect("stop server");
            }
        }
    }
}

fn serve(arg: u64) -> ! {
    // SAFETY: 根线程保活参数和 Reply；每条请求只建立一条回复关系。
    unsafe {
        let args = &*(arg as *const Call);
        let port = args.port.into();
        let (requested, returned) = (args.requested, args.returned);
        let response = MessageInfo::new(REPLY_LABEL, returned as u64);
        let request = receive_registers!(recv_call, requested, [port, args.reply]);
        request.check(BADGE, REQUEST_LABEL, &REQUEST[..requested], requested);
        // 第一个回复与下一次接收合并在同一次调用里。
        let next = exchange_registers!(
            reply,
            _recv_call,
            returned,
            requested,
            [port, response, args.reply],
            &RESPONSE
        );
        next.check(BADGE, REQUEST_LABEL, &REQUEST[..requested], requested);
        send_registers!(reply, returned, [args.reply, response], &RESPONSE);

        // 第二次回复后高优先级的客户端先排入第三条请求。
        let queued = receive_registers!(try_recv_call, requested, [port, args.reply]);
        queued.check(BADGE, REQUEST_LABEL, &REQUEST[..requested], requested);
        send_registers!(reply, returned, [args.reply, response], &RESPONSE);
    }
    park()
}
