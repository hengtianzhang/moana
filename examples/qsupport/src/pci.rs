//! `PCIe` root complex enumeration, memory BAR, and MSI configuration.

use moana_std::boot::{BootMemoryKind, InitialCap};
use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType, Untyped, VmAttributes};
use moana_std::moa::mmio::{readb, readl, readw, writel, writew};
use moana_std::moa::sizes::Sizes;

use crate::Setup;

const MSI: u8 = 0x05;
const FUNCTION_BYTES: usize = usize::SZ_4K;

#[derive(Debug)]
struct Bar {
    offset: usize,
    low: u32,
    high: Option<u32>,
}

impl Bar {
    unsafe fn size(&self, config: usize) -> u64 {
        let low = config + self.offset;
        // SAFETY: The caller has disabled memory and DMA access to the device.
        unsafe {
            writel(low, u32::MAX);
            if self.high.is_some() {
                writel(low + 4, u32::MAX);
            }
            let mask_low = readl(low) & !0xf;
            let mask_high = if let Some(high) = self.high {
                let mask = readl(low + 4);
                writel(low + 4, high);
                mask
            } else {
                u32::MAX
            };
            writel(low, self.low);
            (u64::from(mask_high) << 32 | u64::from(mask_low)).wrapping_neg()
        }
    }
}

/// ECAM mapping for the `PCIe` root bus.
#[derive(Debug)]
pub struct PciRoot {
    config: usize,
}

impl PciRoot {
    /// Map the ECAM of the root bus.
    /// # Panics
    ///
    /// Triggers when ECAM is not granted or cannot be mapped.
    /// # Safety
    ///
    /// Caller exclusively owns the assigned ECAM, target virtual address,
    /// launch slot, and IPC buffer.
    pub unsafe fn map(setup: &mut Setup, ecam: u64, address: usize) -> Self {
        let source = device_untyped(setup, ecam);
        // SAFETY: The caller exclusively owns this device window and virtual address.
        unsafe {
            let slot = setup.retype(source, ObjectType::Page2M, 0, 1);
            setup.map(
                Cap::from(slot),
                Setup::vspace(),
                address as u64,
                CapRights::READ | CapRights::WRITE,
                VmAttributes::DEVICE,
            );
        }
        Self { config: address }
    }

    /// Enumerate features present on the root bus.
    /// # Safety
    ///
    /// ECAM mappings must remain valid during iteration.
    pub unsafe fn functions(&self) -> impl Iterator<Item = PciFunction> + '_ {
        (0..=u8::MAX).filter_map(|requester| {
            let config = self.config + usize::from(requester) * FUNCTION_BYTES;
            // SAFETY: This range is entirely within the already-mapped root bus ECAM page.
            let identity = unsafe { readl(config) };
            (identity & 0xffff != 0xffff).then_some(PciFunction { config, requester, identity })
        })
    }
}

/// Enumerated `PCIe` functions.
#[derive(Debug)]
pub struct PciFunction {
    config: usize,
    requester: u8,
    identity: u32,
}

impl PciFunction {
    /// Requester ID of the root bus.
    pub const fn requester(&self) -> u8 {
        self.requester
    }

    /// Device ID and Vendor ID in the configuration space.
    pub const fn identity(&self) -> u32 {
        self.identity
    }

    /// Allocate memory BAR and map the first register page.
    /// # Panics
    ///
    /// Triggered when BAR is unavailable, resources are insufficient, or mapping fails.
    /// # Safety
    ///
    /// The device must be in an idle state. The caller holds exclusive access to the device, PCI
    /// memory window, and target virtual address.
    pub unsafe fn map_bar(&self, setup: &mut Setup, aperture: u64, index: u8, address: usize) {
        assert!(index < 6);
        let offset = 0x10 + usize::from(index) * size_of::<u32>();
        // SAFETY: Device idle, caller holds the configuration space and PCI memory window.
        unsafe {
            let command = readw(self.config + 4);
            writew(self.config + 4, command & !0x6);
            let low = readl(self.config + offset);
            let high = match low & 7 {
                0 => None,
                4 if index < 5 => Some(readl(self.config + offset + 4)),
                _ => panic!("unsupported memory BAR"),
            };
            let bar = Bar { offset, low, high };
            let size = bar.size(self.config);
            assert!(size.is_power_of_two(), "invalid BAR size");
            let bytes = size.max(u64::SZ_4K);
            let source = device_untyped(setup, aperture);
            let slot = setup.slots(1);
            let end = cap::untyped_retype(
                source,
                ObjectType::Untyped,
                bytes,
                &setup.root,
                slot,
                1,
                bytes,
            )
            .expect("allocate PCI BAR");
            let physical = aperture + end - bytes;
            let lower = u32::try_from(physical & u64::from(u32::MAX)).unwrap();
            if high.is_some() {
                writel(self.config + offset + 4, u32::try_from(physical >> 32).unwrap());
            } else {
                assert_eq!(u64::from(lower), physical, "32-bit BAR outside its address space");
            }
            writel(self.config + offset, lower | (low & 0xf));
            setup.map_pages(Cap::from(slot), address as u64, 1, VmAttributes::DEVICE);
            writew(self.config + 4, command | (1 << 10) | (1 << 1));
        }
    }

    /// Configure unidirectional MSI.
    /// # Panics
    ///
    /// Triggered when MSI capability is missing or the message address exceeds the device's
    /// supported bit width.
    /// # Safety
    ///
    /// The caller must exclusively hold an idle device and bind the corresponding interrupt.
    pub unsafe fn enable_msi(&self, address: u64, data: u16) {
        assert_eq!(address & 3, 0, "MSI address must be aligned");
        // SAFETY: Caller exclusively owns the configuration space and has bound the IRQ
        // corresponding to the message.
        unsafe {
            let base = self.capability(MSI);
            let control = readw(base + 2) & !0x71;
            writew(base + 2, control);
            let low = u32::try_from(address & u64::from(u32::MAX)).unwrap();
            let high = u32::try_from(address >> 32).unwrap();
            let message_data = if control & (1 << 7) == 0 {
                assert_eq!(high, 0, "32-bit MSI address out of range");
                base + 8
            } else {
                writel(base + 8, high);
                base + 12
            };
            writel(base + 4, low);
            writew(message_data, data);
            if control & (1 << 8) != 0 {
                let mask = message_data + 4;
                writel(mask, readl(mask) & !1);
            }
            writew(self.config + 4, readw(self.config + 4) | (1 << 2));
            writew(base + 2, control | 1);
        }
    }

    unsafe fn capability(&self, id: u8) -> usize {
        // SAFETY: Configuration page is valid. Check the offset of each entry in the traditional
        // capability linked list.
        unsafe {
            assert_ne!(readw(self.config + 6) & (1 << 4), 0, "PCI capability list missing");
            let mut offset = readb(self.config + 0x34);
            for _ in 0..48 {
                if !(0x40..=0xfc).contains(&offset) || offset & 3 != 0 {
                    break;
                }
                let entry = self.config + usize::from(offset);
                if readb(entry) == id {
                    return entry;
                }
                offset = readb(entry + 1);
            }
        }
        panic!("PCI capability {id:#x} not found");
    }
}

fn device_untyped(setup: &Setup, start: u64) -> Cap<Untyped> {
    let region = setup
        .memory
        .iter()
        .find(|entry| entry.kind == BootMemoryKind::Device && entry.range.start.value() == start)
        .expect("PCI device window");
    Cap::from(region.slot)
}

/// Bind the LPI for this core to a notification with badge.
/// # Panics
///
/// This core triggers a failure when the LPI or capability operation is not assigned.
/// # Safety
///
/// The caller must exclusively own the startup slot and IPC buffer.
pub unsafe fn bind_lpi(setup: &mut Setup, intid: u32, badge: u64) -> Cap<Notification> {
    // SAFETY: Caller owns the capability, buffer, and binding state.
    unsafe {
        let handler = setup.object(ObjectType::IrqHandler, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let delivery = setup.badge(notification, CapRights::WRITE, badge);
        let control = Cap::from(InitialCap::IrqControl.value());
        cap::irq_control_configure_handler(control, handler, u64::from(intid))
            .expect("configure local LPI handler");
        cap::irq_handler_set_notification(handler, delivery).expect("bind LPI notification");
        notification
    }
}
