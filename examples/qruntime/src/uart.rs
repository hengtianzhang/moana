//! QEMU virt 的 PL011，由 CPU0 服务线程独占发送。

use moana_std::moa::mmio;

const DR: usize = 0;
const FR: usize = 0x18;
const IMSC: usize = 0x38;
const RIS: usize = 0x3c;
const ICR: usize = 0x44;

const BUSY: u32 = 1 << 3;
const TX_FULL: u32 = 1 << 5;
const TX_IRQ: u32 = 1 << 5;

#[derive(Debug)]
pub(super) struct Pl011(usize);

impl Pl011 {
    pub(super) unsafe fn new(address: usize) -> Self {
        // SAFETY: 调用方已建立 Device 映射，并独占寄存器。
        unsafe {
            mmio::writel(address + IMSC, 0);
            mmio::writel(address + ICR, TX_IRQ);
        }
        Self(address)
    }

    pub(super) fn write(&self, bytes: &[u8]) -> usize {
        // SAFETY: 运行时保持映射，服务线程独占发送 FIFO。
        unsafe {
            for (index, &byte) in bytes.iter().enumerate() {
                if mmio::readl(self.0 + FR) & TX_FULL != 0 {
                    return index;
                }
                mmio::writel(self.0 + DR, u32::from(byte));
            }
        }
        bytes.len()
    }

    pub(super) fn tx_interrupt(&self, enabled: bool) {
        // SAFETY: 只有服务线程修改 PL011 的中断掩码。
        unsafe { mmio::writel(self.0 + IMSC, if enabled { TX_IRQ } else { 0 }) };
    }

    pub(super) fn tx_pending(&self) -> bool {
        // SAFETY: UART 映射保持有效，RIS 为只读。
        unsafe { mmio::readl(self.0 + RIS) & TX_IRQ != 0 }
    }

    pub(super) fn busy(&self) -> bool {
        // SAFETY: UART 映射保持有效，FR 为只读。
        unsafe { mmio::readl(self.0 + FR) & BUSY != 0 }
    }
}
