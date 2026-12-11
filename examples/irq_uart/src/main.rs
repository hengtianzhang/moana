//! 独占 QEMU 的 PL011 和串口 SPI，观察第二次中断如何等待用户 Ack。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::fmt::Write;
use core::{fmt, ptr, slice};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{
    self, CAP_ADDRESS_BITS, Cap, CapData, CapPath, CapRights, ObjectType, VmAttributes,
};
use moana_std::ipc::{self, Badge};
use moana_std::moa::mmio;
use moana_std::moa::sizes::Sizes;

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
        // SAFETY: CPU0 独占已经映射的 UART。
        unsafe {
            while mmio::readl(self.0 + FR) & TX_FULL != 0 {
                core::hint::spin_loop();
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
    // SAFETY: 根任务入口提供启动信息，只有 CPU0 分得 PL011 和 SPI。
    let info = unsafe { &*ptr::with_exposed_provenance::<RootBootInfo>(bootarg()) };
    if info.cpuid == 0 {
        // SAFETY: QEMU 把 UART 和 SPI 独占授予 CPU0，其他核保持空闲。
        unsafe { demonstrate(info) };
    }
    loop {
        core::hint::spin_loop();
    }
}

unsafe fn demonstrate(info: &RootBootInfo) {
    // SAFETY: 根线程独占这些授权、空槽、页表与外设寄存器。
    unsafe {
        ipc::set_ipc_buffer(info.ipc_buffer);
        let base = info.ipc_buffer.addr() + usize::SZ_4K;
        let mut uart = Uart(base);
        let table = ptr::from_ref(info).addr() + info.memory.offset as usize;
        let regions: &[BootMemory] =
            slice::from_raw_parts(ptr::with_exposed_provenance(table), info.memory.count as usize);
        let private = regions
            .iter()
            .find(|r| {
                r.kind == BootMemoryKind::Private
                    && r.range.end.value() - r.range.start.value() >= u64::SZ_4K
            })
            .expect("private Untyped");
        let device = regions
            .iter()
            .find(|r| r.kind == BootMemoryKind::Device && r.range.start.value() == UART_PHYS)
            .expect("PL011 device page");
        let root = Cap::from(InitialCap::RootCNode.value());
        let vspace = Cap::from(InitialCap::RootVSpace.value());
        let direct = CapPath { root, index: 0, depth: 0 };
        let slot = info.first_free_slot;
        let create = |source, object, dest| {
            cap::untyped_retype(Cap::from(source), object, 0, &direct, dest, 1, 0)
                .expect("retype IRQ example object");
        };
        create(device.slot, ObjectType::Page4K, slot);
        cap::page_map(
            Cap::from(slot),
            vspace,
            base as u64,
            CapRights::READ | CapRights::WRITE,
            VmAttributes::DEVICE,
        )
        .expect("map PL011");
        create(private.slot, ObjectType::IrqHandler, slot + 1);
        create(private.slot, ObjectType::Notification, slot + 2);
        let handler = Cap::from(slot + 1);
        let notification = Cap::from(slot + 2);
        let path = |index| CapPath { root, index, depth: CAP_ADDRESS_BITS };
        cap::cnode_mint(
            &path(slot + 3),
            &path(slot + 2),
            CapRights::WRITE,
            CapData::badge(Badge::from(BADGE)),
        )
        .expect("mint UART badge");

        mmio::writel(base + IMSC, 0);
        mmio::writel(base + ICR, TX_INTERRUPT);
        cap::irq_control_configure_handler(
            Cap::from(InitialCap::IrqControl.value()),
            handler,
            UART_SPI,
        )
        .expect("claim UART SPI");
        cap::irq_handler_set_notification(handler, Cap::from(slot + 3)).expect("bind UART IRQ");
        cap::irq_handler_ack(handler).expect("enable UART IRQ");
        mmio::writel(base + IMSC, TX_INTERRUPT);

        uart.transmit(b'1');
        assert_eq!(cap::wait(notification).value(), BADGE);
        mmio::writel(base + ICR, TX_INTERRUPT);
        uart.transmit(b'2');
        assert_ne!(mmio::readl(base + RIS) & TX_INTERRUPT, 0);
        assert_eq!(cap::try_wait(notification).value(), 0);
        cap::irq_handler_ack(handler).expect("allow the second UART IRQ");
        assert_eq!(cap::wait(notification).value(), BADGE);

        mmio::writel(base + ICR, TX_INTERRUPT);
        cap::irq_handler_clear(handler).expect("clear IRQ binding");
        uart.transmit(b'3');
        assert_ne!(mmio::readl(base + RIS) & TX_INTERRUPT, 0);
        assert_eq!(cap::try_wait(notification).value(), 0);
        mmio::writel(base + IMSC, 0);
        mmio::writel(base + ICR, TX_INTERRUPT);
        writeln!(
            uart,
            "\nPL011 SPI {UART_SPI}: received badge {BADGE:#x} twice, with an Ack between"
        )
        .expect("write serial report");
        writeln!(uart, "  after clearing the binding, TX raised no notification")
            .expect("write clear report");
        while mmio::readl(base + FR) & BUSY != 0 {
            core::hint::spin_loop();
        }
        cap::system_off(Cap::from(InitialCap::PowerControl.value())).expect("shut down QEMU");
    }
}
