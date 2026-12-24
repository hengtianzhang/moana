//! Only CPU0's service thread writes to the PL011.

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
        // SAFETY: The caller has established Device mapping and exclusively holds the registers.
        unsafe {
            mmio::writel(address + IMSC, 0);
            mmio::writel(address + ICR, TX_IRQ);
        }
        Self(address)
    }

    pub(super) fn write(&self, bytes: &[u8]) -> usize {
        // SAFETY: Runtime maintains the mapping. The service thread exclusively owns the send FIFO.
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
        // SAFETY: Only the service thread modifies the PL011 interrupt mask.
        unsafe { mmio::writel(self.0 + IMSC, if enabled { TX_IRQ } else { 0 }) };
    }

    pub(super) fn tx_pending(&self) -> bool {
        // SAFETY: UART mapping remains valid. RIS is read-only.
        unsafe { mmio::readl(self.0 + RIS) & TX_IRQ != 0 }
    }

    pub(super) fn busy(&self) -> bool {
        // SAFETY: UART mapping remains valid, FR is read-only.
        unsafe { mmio::readl(self.0 + FR) & BUSY != 0 }
    }
}
