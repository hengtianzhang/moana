//! Enumerate the `PCIe` root bus and verify static MSI routing.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::cap;
use moana_std::moa::barrier::cpu_relax;
use moana_std::moa::mmio::{readl, writel};
use moana_std::moa::sizes::Sizes;
use qsupport::{
    PciFunction, PciRoot, Setup, bind_lpi, boot_info, counter, millis, shared_page, tick_rate,
};

const SHARED_VA: usize = usize::SZ_32M;
const ECAM_VA: usize = usize::SZ_64M;
const BAR_VA: usize = usize::SZ_128M;

const EDU_ID: u32 = 0x11e8_1234;
const EDU_IRQ_STATUS: usize = 0x24;
const EDU_IRQ_RAISE: usize = 0x60;
const EDU_IRQ_ACK: usize = 0x64;

struct Route {
    requester: u8,
    event: u16,
    cpu: u32,
}

impl Route {
    fn parse(line: &str) -> Self {
        let mut fields = line.split_ascii_whitespace();
        Self {
            requester: fields.next().unwrap().parse().unwrap(),
            event: fields.next().unwrap().parse().unwrap(),
            cpu: fields.next().unwrap().parse().unwrap(),
        }
    }
}

struct Config<'a> {
    ecam: u64,
    aperture: u64,
    message_address: u64,
    owner: u32,
    routes: &'a str,
}

impl Config<'_> {
    fn load() -> Option<Self> {
        let config = option_env!("MOANA_EXAMPLE_PCIE_MSI")?;
        let (header, routes) = config.split_once('\n').expect("PCIe MSI header");
        let mut fields = header.split_ascii_whitespace();
        Some(Self {
            ecam: fields.next().unwrap().parse().unwrap(),
            aperture: fields.next().unwrap().parse().unwrap(),
            message_address: fields.next().unwrap().parse().unwrap(),
            owner: fields.next().unwrap().parse().unwrap(),
            routes,
        })
    }

    fn routes(&self) -> impl Iterator<Item = Route> + '_ {
        self.routes.lines().map(Route::parse)
    }
}

fn wait_stage(state: &AtomicU64, expected: u64) {
    let deadline = counter() + tick_rate().nanos_to_ticks_ceil(millis(3000)).unwrap();
    while state.load(Ordering::Acquire) < expected {
        assert!(counter() < deadline, "timed out waiting for MSI stage {expected}");
        cpu_relax();
    }
}

struct Edu {
    registers: usize,
}

impl Edu {
    unsafe fn map(device: &PciFunction, setup: &mut Setup, aperture: u64, address: usize) -> Self {
        assert_eq!(device.identity(), EDU_ID, "no MSI stimulus driver for this PCI function");
        // SAFETY: Device idle, caller holds exclusive PCI resource.
        unsafe { device.map_bar(setup, aperture, 0, address) };
        Self { registers: address }
    }

    fn raise(&self) {
        // SAFETY: Register page has been mapped.
        unsafe { writel(self.registers + EDU_IRQ_RAISE, 1) };
    }

    fn acknowledge(&self) {
        // SAFETY: Driver has exclusive mapping of the registered page.
        unsafe {
            assert_eq!(readl(self.registers + EDU_IRQ_STATUS), 1);
            writel(self.registers + EDU_IRQ_ACK, 1);
        }
    }
}

#[moana_std::main]
fn main() {
    let config = Config::load().expect("run the PCIe MSI example through xtask");
    // SAFETY: Each core has exclusive access to IPC buffers and is assigned
    // dedicated devices and interrupts.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let cpu = setup.info.cpuid;
        if cpu != config.owner && setup.info.lpi_intids.count == 0 {
            return;
        }
        let coordination = shared_page(&mut setup, SHARED_VA);
        let pci = (cpu == config.owner).then(|| PciRoot::map(&mut setup, config.ecam, ECAM_VA));
        let mut local_vector = 0;
        for (index, route) in config.routes().enumerate() {
            let state = &coordination[index];
            let receive = (cpu == route.cpu).then(|| {
                let lpis = &setup.info.lpi_intids;
                assert!(local_vector < lpis.count);
                let intid = lpis.base + local_vector;
                local_vector += 1;
                let badge = index as u64 + 1;
                let notification = bind_lpi(&mut setup, intid, badge);
                state.store(1, Ordering::Release);
                move || {
                    assert_eq!(cap::wait(notification).value(), badge);
                    qruntime::println!(
                        "CPU{cpu}: LPI {intid}, badge {badge:#x}, EventID {}",
                        route.event
                    );
                    state.store(2, Ordering::Release);
                }
            });
            let stimulus = if let Some(pci) = pci.as_ref() {
                let device = pci
                    .functions()
                    .find(|device| device.requester() == route.requester)
                    .expect("PCI function for configured MSI route");
                let address = BAR_VA + index * usize::SZ_4K;
                let edu = Edu::map(&device, &mut setup, config.aperture, address);
                wait_stage(state, 1);
                device.enable_msi(config.message_address, route.event);
                qruntime::println!(
                    "PCI 00:{:02x}.{} ID {:08x}: MSI EventID {} to CPU{}",
                    route.requester >> 3,
                    route.requester & 7,
                    device.identity(),
                    route.event,
                    route.cpu
                );
                edu.raise();
                Some(edu)
            } else {
                None
            };
            if let Some(receive) = receive {
                receive();
            }
            if let Some(edu) = stimulus.as_ref() {
                wait_stage(state, 2);
                edu.acknowledge();
            }
        }
        assert_eq!(local_vector, setup.info.lpi_intids.count);
    }
}
