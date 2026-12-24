//! Bind the PL011 interrupt to a badged notification on CPU0.
//!
//! Acknowledge the first interrupt to allow a second delivery, then clear the binding to stop
//! delivery. The example uses the UART and its SPI directly.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::fmt;
use core::fmt::Write;

use moana_std::boot::{BootMemoryKind, InitialCap, RootBootInfo};
use moana_std::cap::{self, Cap, CapRights, ObjectType, VmAttributes};
use moana_std::ipc;
use moana_std::moa::barrier::cpu_relax;
use moana_std::moa::mmio;
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, park};

const UART_PHYS: u64 = 0x0900_0000;
const UART_SPI: u64 = 33;
const DR: usize = 0;
const FR: usize = 0x18;
const IMSC: usize = 0x38;
const RIS: usize = 0x3c;
const ICR: usize = 0x44;
const BUSY: u32 = 1 << 3;
const TX_FULL: u32 = 1 << 5;
const TX_INTERRUPT: u32 = 1 << 5;
const BADGE: u64 = 0x20;

struct Uart(usize);

impl Uart {
    fn transmit(&self, byte: u8) {
        // SAFETY: CPU0 exclusively owns the already-mapped UART.
        unsafe {
            while mmio::readl(self.0 + FR) & TX_FULL != 0 {
                cpu_relax();
            }
            mmio::writel(self.0 + DR, u32::from(byte));
        }
    }
}

impl Write for Uart {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            if byte == b'\n' {
                self.transmit(b'\r');
            }
            self.transmit(byte);
        }
        Ok(())
    }
}

#[moana_std::main]
fn main() -> ! {
    // SAFETY: The root task entry provides boot information. Only CPU0 is
    // assigned the PL011 and SPI.
    let info = unsafe { boot_info() };
    if info.cpuid == 0 {
        // SAFETY: QEMU grants UART and SPI exclusively to CPU0. Other cores remain idle.
        unsafe { demonstrate(info) };
    }
    park()
}

unsafe fn demonstrate(info: &'static RootBootInfo) {
    // SAFETY: The root thread exclusively holds these grants, empty slots, page tables, and
    // peripheral registers.
    unsafe {
        ipc::set_ipc_buffer(info.ipc_buffer);
        let base = info.ipc_buffer.addr() + usize::SZ_4K;
        let mut uart = Uart(base);
        let mut setup = Setup::new(info, info.first_free_slot);
        let device = setup
            .memory
            .iter()
            .find(|region| {
                region.kind == BootMemoryKind::Device && region.range.start.value() == UART_PHYS
            })
            .expect("PL011 device page");
        setup.map_pages(Cap::from(device.slot), base as u64, 1, VmAttributes::DEVICE);

        let handler = setup.object(ObjectType::IrqHandler, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let delivery = setup.badge(notification, CapRights::WRITE, BADGE);

        mmio::writel(base + IMSC, 0);
        writeln!(uart, "CPU0: Send '1', '2', '3' to test UART interrupt {UART_SPI}")
            .expect("write UART test description");
        while mmio::readl(base + FR) & BUSY != 0 {
            cpu_relax();
        }
        mmio::writel(base + ICR, TX_INTERRUPT);
        cap::irq_control_configure_handler(
            Cap::from(InitialCap::IrqControl.value()),
            handler,
            UART_SPI,
        )
        .expect("claim UART SPI");
        cap::irq_handler_set_notification(handler, delivery).expect("bind UART IRQ");
        cap::irq_handler_ack(handler).expect("enable UART IRQ");
        mmio::writel(base + IMSC, TX_INTERRUPT);

        uart.transmit(b'1');
        assert_eq!(cap::wait(notification).value(), BADGE);
        mmio::writel(base + ICR, TX_INTERRUPT);
        // Device resuming sends interrupt: first verify no notification is pending, then Ack the
        // previous delivery.
        uart.transmit(b'2');
        assert_ne!(mmio::readl(base + RIS) & TX_INTERRUPT, 0);
        assert_eq!(cap::try_wait(notification).value(), 0);
        cap::irq_handler_ack(handler).expect("allow the second UART IRQ");
        assert_eq!(cap::wait(notification).value(), BADGE);

        mmio::writel(base + ICR, TX_INTERRUPT);
        // Trigger once after unbinding, distinguishing between device
        // suspend and kernel notification.
        cap::irq_handler_clear(handler).expect("clear IRQ binding");
        uart.transmit(b'3');
        assert_ne!(mmio::readl(base + RIS) & TX_INTERRUPT, 0);
        assert_eq!(cap::try_wait(notification).value(), 0);
        mmio::writel(base + IMSC, 0);
        mmio::writel(base + ICR, TX_INTERRUPT);
        // Interrupts are enabled only for probe byte transmission. Stage indications trigger
        // additional interrupt-driven transmissions.
        writeln!(uart, "\n  Sent '1': received notification badge {BADGE:#x}")
            .expect("write first interrupt report");
        writeln!(uart, "  Sent '2': delivery waited for Ack, then returned badge {BADGE:#x}")
            .expect("write Ack report");
        writeln!(
            uart,
            "  Sent '3' after unbinding: UART raised an interrupt, root got no notification"
        )
        .expect("write clear report");
        while mmio::readl(base + FR) & BUSY != 0 {
            cpu_relax();
        }
        cap::system_off(Cap::from(InitialCap::PowerControl.value())).expect("shut down QEMU");
    }
}
