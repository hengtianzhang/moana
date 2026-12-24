//! QEMU virt's PL031 real-time clock.

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{Cap, VmAttributes};
use moana_std::moa::mmio;

use crate::Setup;

const PHYS: u64 = 0x0901_0000;
const DR: usize = 0;
const MR: usize = 0x04;
const CR: usize = 0x0c;
const IMSC: usize = 0x10;
const ICR: usize = 0x1c;

/// Mapped PL031 register page.
#[derive(Debug)]
pub struct Pl031 {
    base: usize,
}

impl Pl031 {
    /// SPI INTID for the PL031 on QEMU virt.
    pub const SPI: u64 = 34;

    /// Map the PL031 page mapping granted in the boot information to the root task.
    ///
    /// # Panics
    ///
    /// Triggers when the startup configuration does not grant PL031 page or
    /// derivative, mapping failure.
    ///
    /// # Safety
    ///
    /// The caller must exclusively hold PL031, the target virtual page, and the boot resources
    /// required for the mapping, and must retain the device mapping during usage of this object.
    pub unsafe fn map(setup: &mut Setup, base: usize) -> Self {
        let region = setup
            .memory
            .iter()
            .find(|region| {
                region.kind == BootMemoryKind::Device && region.range.start.value() == PHYS
            })
            .expect("PL031 RTC device page");
        // SAFETY: The caller retains the idle target page and exclusively holds the untyped and
        // root thread resource.
        unsafe { setup.map_pages(Cap::from(region.slot), base as u64, 1, VmAttributes::DEVICE) };
        Self { base }
    }

    /// Generate a timer interrupt after a specified number of seconds.
    pub fn arm_after(&mut self, seconds: u32) {
        self.disarm();
        // SAFETY: Mapped and exclusively mapped at construction time for the PL031 register page.
        unsafe {
            mmio::writel(self.base + CR, 1);
            let now = mmio::readl(self.base + DR);
            mmio::writel(self.base + MR, now.wrapping_add(seconds));
            mmio::writel(self.base + IMSC, 1);
        }
    }

    /// Mask the timer interrupt and clear the pending status at the device level.
    pub fn disarm(&mut self) {
        // SAFETY: Mapped and exclusively mapped at construction time for the PL031 register page.
        unsafe {
            mmio::writel(self.base + IMSC, 0);
            mmio::writel(self.base + ICR, 1);
        }
    }
}
