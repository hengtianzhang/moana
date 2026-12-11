//! CPU0 的串口服务线程，处理 SGI 和 UART 发送中断。

use core::slice;

use moana_std::cap::{self, Cap, IpiSignal, IrqHandler, Notification, ObjectType};
use moana_std::moa::sync::InitOnce;
use moana_std::sched;
use qsupport::Setup;

use super::ring::Ring;
use super::setup::{self, SGI, SGI_BADGE, UART_BADGE, UART_BASE, UART_INTID, ring_address};
use super::uart::Pl011;

static SERVER: InitOnce<Server> = InitOnce::uninit();

/// 一次唤醒最多发送的字节数。
const TX_BATCH: usize = 256;

struct Server {
    rings: &'static [Ring],
    uart: Pl011,
    notification: Cap<Notification>,
    sgi: Cap<IrqHandler>,
    tx: Cap<IrqHandler>,
    sender: Cap<IpiSignal>,
}

enum Drain {
    Empty,
    Blocked,
    More,
}

struct Reader {
    cpu: usize,
    offset: usize,
}

impl Reader {
    fn drain(&mut self, server: &Server) -> Drain {
        let mut empty = 0;
        let mut remaining = TX_BATCH;
        while empty < server.rings.len() {
            let ring = &server.rings[self.cpu];
            if ring.is_empty() {
                self.advance(server.rings.len());
                empty += 1;
                continue;
            }
            empty = 0;
            // SAFETY: 服务线程是唯一消费者，已通过 head 确认此环有记录。
            let written = unsafe {
                ring.consume(&mut self.offset, remaining, |bytes| server.uart.write(bytes))
            };
            remaining -= written;
            if self.offset == 0 && written != 0 {
                self.advance(server.rings.len());
            }
            if remaining == 0 {
                return Drain::More;
            }
            if self.offset != 0 || written == 0 {
                return Drain::Blocked;
            }
        }
        Drain::Empty
    }

    const fn advance(&mut self, count: usize) {
        self.cpu += 1;
        if self.cpu == count {
            self.cpu = 0;
        }
    }
}

/// CPU0 调用一次，须已映射所有记录环并独占串口与中断。
pub(super) unsafe fn start(resources: &mut Setup, cpu_count: usize, sender: Cap<IpiSignal>) {
    // SAFETY: CPU0 映射了全部环并独占 UART，恢复线程前只发布一次 SERVER。
    unsafe {
        setup::map_uart(resources);
        let notification = resources.object(ObjectType::Notification, 0);
        let sgi = setup::receiver(resources, notification, SGI, SGI_BADGE);
        let tx = setup::receiver(resources, notification, UART_INTID, UART_BADGE);
        SERVER.set(Server {
            rings: slice::from_raw_parts(ring_address(0) as *const Ring, cpu_count),
            uart: Pl011::new(UART_BASE),
            notification,
            sgi,
            tx,
            sender,
        });
        setup::start_worker(resources, serve);
    }
}

fn serve() -> ! {
    // SAFETY: 根线程先发布 SERVER，再恢复唯一的服务线程。
    let server = unsafe { SERVER.get_ref() };
    let mut reader = Reader { cpu: 0, offset: 0 };
    loop {
        // SAFETY: 服务线程独占接收端和中断确认，操作仅读写寄存器。
        unsafe {
            let badge = cap::wait(server.notification).value();
            if badge & SGI_BADGE != 0 {
                cap::irq_handler_ack(server.sgi).expect("acknowledge console SGI");
            }
            let outcome = reader.drain(server);
            let more = matches!(outcome, Drain::More);
            let wait_tx = matches!(outcome, Drain::Blocked) || more && server.uart.tx_pending();
            server.uart.tx_interrupt(wait_tx);
            if badge & UART_BADGE != 0 {
                cap::irq_handler_ack(server.tx).expect("acknowledge console TX interrupt");
            }
            if more && !wait_tx {
                cap::ipi_signal(server.sender);
            }
        }
    }
}

/// 串口服务启动后由 CPU0 调用，只读取 UART 的发送状态。
pub(super) unsafe fn flush_uart() {
    // SAFETY: 调用者保证已发布 SERVER，串口映射在整个运行期间有效。
    let uart = unsafe { &SERVER.get_ref().uart };
    while uart.busy() {
        sched::yield_budget();
    }
}
