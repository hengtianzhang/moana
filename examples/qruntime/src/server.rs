//! CPU0's UART service thread, handling SGI and UART transmit interrupts.

use core::slice;

use moana_std::cap::{self, Cap, IpiSignal, IrqHandler, Notification, ObjectType};
use moana_std::moa::sync::InitOnce;
use moana_std::sched;
use qsupport::Setup;

use super::ring::Ring;
use super::setup::{self, SGI, SGI_BADGE, UART_BADGE, UART_BASE, UART_INTID, ring_address};
use super::uart::Pl011;

static SERVER: InitOnce<Server> = InitOnce::uninit();

/// The maximum number of bytes that can be sent during a single wake-up.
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
            // SAFETY: The service thread is the only consumer, and record presence has been
            // confirmed via head.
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

/// CPU0 calls this once, requiring all record rings to be mapped and serial port and interrupts to
/// be exclusively claimed.
pub(super) unsafe fn start(resources: &mut Setup, cpu_count: usize, sender: Cap<IpiSignal>) {
    // SAFETY: CPU0 maps all rings and exclusively owns the UART. A SERVER is published once prior
    // to thread restoration.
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
    // SAFETY: The root thread first publishes SERVER, then resumes the sole service thread.
    let server = unsafe { SERVER.get_ref() };
    let mut reader = Reader { cpu: 0, offset: 0 };
    loop {
        // SAFETY: Service thread exclusively handles receive endpoint and interrupt acknowledgment,
        // with operations limited to register reads and writes.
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

/// After the serial port service is started, it is invoked by CPU0, which only reads
/// the UART transmit status.
pub(super) unsafe fn flush_uart() {
    // SAFETY: The caller guarantees that SERVER has been published, and the UART mapping remains
    // valid throughout runtime.
    let uart = unsafe { &SERVER.get_ref().uart };
    while uart.busy() {
        sched::yield_budget();
    }
}
