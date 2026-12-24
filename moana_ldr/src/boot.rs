//! Assembly startup completes, and this core enters the loader Rust entry
//! after core initialization.

use core::mem::offset_of;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use moa_barrier::{cpu_relax, inner_store_complete};
use moa_boot::{BootInfo, KernelBootStatus, PAGE_SIZE};
use moa_uapi::{PhysAddr, PhysRange};

use crate::arch::{enable_exceptions, enter_kernel, loader_range};
use crate::config::LoaderConfig;
use crate::cpus::{bringup, cpus_init_cpu, psci_init, publish_secondary_online};
use crate::drivers;
use crate::mmap::phys_ranges;
use crate::packages::{BootPackages, KernelLaunch};
use crate::tick::{tick, tick_init};

const KERNEL_BOOT_TIMEOUT_SECS: u64 = 5;

// The primary core publishes each handoff in turn. Reuse the slot only after the
// previous core acknowledges.
static TARGET: AtomicUsize = AtomicUsize::new(0);

struct LaunchSlot {
    entry: AtomicU64,
    bootinfo: AtomicU64,
    pgd: AtomicU64,
}

static LAUNCH: LaunchSlot =
    LaunchSlot { entry: AtomicU64::new(0), bootinfo: AtomicU64::new(0), pgd: AtomicU64::new(0) };

/// Rust entry point for the loader's primary core.
///
/// # Safety
///
/// The primary core must enter once after installing Device mappings, clearing BSS and preparing
/// the board's serial port.
/// On entry, IRQs on this core must already be masked.
/// `cpuid` must index the primary core in `C::CPU_MAP`.
/// `allocated_end` is the end of the physical pages consumed by early table allocation.
pub(crate) unsafe extern "Rust" fn primary<C: LoaderConfig>(cpuid: usize, allocated_end: u64) -> ! {
    C::early_init();

    drivers::serial_init::<C>();
    println!("Moana loader on {}", C::BOARDNAME);
    tick_init::<C>();
    psci_init::<C>();

    // SAFETY: The primary core exclusively owns the controller. Device mappings are valid and local
    // IRQs remain masked.
    let irq_count = unsafe { drivers::irqchip_init_global::<C>() };
    bringup::<C>(cpuid);
    // SAFETY: The primary core exclusively owns the distributor. All secondary cores have published
    // their local initialization results.
    unsafe {
        drivers::irqchip_init_cpu::<C>(cpuid);
        drivers::irqchip_init_spi_routes::<C>();
    }
    enable_exceptions();

    println!("Shared memory layout:");
    phys_ranges("Shared RAM", C::SHARED_RAM);

    let packages = BootPackages::from_linker();
    assert!(!packages.kernel.is_empty(), "missing embedded kernel.pkg");
    println!(
        "Boot packages: kernel.pkg={} bytes, app.pkg={} bytes",
        packages.kernel.len(),
        packages.app.len(),
    );

    let loader = loader_range();
    let tables = PhysRange::new(C::LOADER_ALLOC_RAM.start.value().max(PAGE_SIZE), allocated_end);
    // SAFETY: All cores completed local GIC initialization. The primary core exclusively owns the
    // boot package and destination memory for hardware tables.
    let packages = unsafe { packages.prepare::<C>(cpuid, &loader, &tables) };

    let boot_timeout = const { C::COUNTER_FREQUENCY_HZ as u64 * KERNEL_BOOT_TIMEOUT_SECS };
    for secondary in (0..C::CPU_MAP.len()).filter(|&secondary| secondary != cpuid) {
        // SAFETY: The target secondary core is still waiting in the loader. The load layout was
        // validated before releasing any core.
        let (launch, bootinfo_pa) = unsafe { packages.load_cpu::<C>(secondary, irq_count, false) };
        inner_store_complete();
        LAUNCH.entry.store(launch.entry, Ordering::Relaxed);
        LAUNCH.bootinfo.store(launch.bootinfo, Ordering::Relaxed);
        LAUNCH.pgd.store(launch.pgd.value(), Ordering::Relaxed);
        print!("Releasing CPU{secondary} to kernel ...");
        let start = tick();
        TARGET.store(secondary + 1, Ordering::Release);

        let status =
            (bootinfo_pa.value() + offset_of!(BootInfo, kernel_status) as u64) as *const AtomicU32;
        // SAFETY: The BootInfo has been initialized, the kernel keeps this page valid, and both
        // sides perform atomic access to the status field.
        let status = unsafe { &*status };
        loop {
            let expired = tick().wrapping_sub(start) >= boot_timeout;
            match KernelBootStatus::from(status.load(Ordering::Acquire)) {
                KernelBootStatus::PENDING => {
                    assert!(!expired, "timed out waiting for CPU{secondary} kernel boot status");
                },
                KernelBootStatus::ACK => {
                    status.store(KernelBootStatus::RELEASED.value(), Ordering::Release);
                    println!(" {} received", KernelBootStatus::ACK);
                    break;
                },
                failure => panic!("CPU{secondary} kernel boot failed: {failure}"),
            }
            cpu_relax();
        }
    }

    // SAFETY: All secondary cores have left the loader. The primary core's load layout is valid.
    let (launch, _) = unsafe { packages.load_cpu::<C>(cpuid, irq_count, true) };

    C::late_init();
    println!("Jumping to kernel on boot CPU{cpuid}");
    // SAFETY: The kernel image, entry page table, and BootInfo for this core have been loaded.
    unsafe { enter_kernel(&launch) }
}

/// Rust entry point for secondary cores in the loader.
///
/// # Safety
///
/// On bare-metal target, the startup assembly must have installed this core's exclusive stack and
/// exception vectors, and must keep IRQ masked.
/// The primary core's static data, Device mappings, serial setup and global interrupt controller
/// configuration must be visible to this core.
/// `cpuid` must be the index of this core in `C::CPU_MAP`.
pub(crate) unsafe extern "Rust" fn secondary<C: LoaderConfig>(cpuid: usize) -> ! {
    assert_eq!(cpus_init_cpu::<C>(), cpuid, "secondary CPU ID does not match its affinity");
    // SAFETY: The primary core published global configuration before CPU_ON. The secondary core
    // initializes its local interface with IRQs masked.
    unsafe { drivers::irqchip_init_cpu::<C>(cpuid) };
    enable_exceptions();
    publish_secondary_online(cpuid);

    while TARGET.load(Ordering::Acquire) != cpuid + 1 {
        cpu_relax();
    }
    C::secondary_init();

    let launch = KernelLaunch {
        entry: LAUNCH.entry.load(Ordering::Relaxed),
        bootinfo: LAUNCH.bootinfo.load(Ordering::Relaxed),
        pgd: PhysAddr::from(LAUNCH.pgd.load(Ordering::Relaxed)),
    };
    // SAFETY: Acquire guarantees image visibility, page table, and boot information are visible.
    unsafe { enter_kernel(&launch) }
}
