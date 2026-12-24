//! Start secondary cores one at a time via PSCI and synchronize their initialization status.

use core::sync::atomic::{AtomicUsize, Ordering};

use moa_barrier::cpu_relax;

use super::{cpus_init_cpu, psci};
use crate::arch::__secondary_entry;
use crate::config::LoaderConfig;
use crate::tick::tick;

// Zero means no secondary core is online yet. Otherwise this holds the logical ID of the last
// secondary core to come online plus one.
static ONLINE: AtomicUsize = AtomicUsize::new(0);

/// Start the secondary cores specified by the board and wait for their local interrupt
/// interfaces to initialize.
///
/// The primary core calls this once after preparing the page tables, serial port and global
/// interrupt controller.
/// `primary` is the index of the primary core in `C::CPU_MAP`.
pub(crate) fn bringup<C: LoaderConfig>(primary: usize) {
    let entry = __secondary_entry::<C> as *const () as usize;

    println!("Bringing up secondary CPUs ...");
    assert_eq!(cpus_init_cpu::<C>(), primary, "primary CPU ID does not match its affinity");

    let secondaries = C::CPU_MAP.iter().enumerate().filter(|(cpuid, _)| *cpuid != primary);
    for (cpuid, cpu) in secondaries {
        let affinity = cpu.mpidr_affinity();
        // SAFETY: The primary core completed shared initialization. The entry uses an identity
        // mapping. The target core is off and has an exclusive stack slot.
        let status = unsafe { psci::cpu_on(C::PSCI_CONDUIT, affinity, entry, cpuid) };
        assert_eq!(status, 0, "PSCI CPU_ON failed for affinity {affinity:#010x}");

        let expected = cpuid + 1;
        let start = tick();
        while ONLINE.load(Ordering::Acquire) != expected {
            assert!(
                tick().wrapping_sub(start) < u64::from(C::COUNTER_FREQUENCY_HZ)
                    || ONLINE.load(Ordering::Acquire) == expected,
                "timed out waiting for CPU affinity {affinity:#010x}"
            );
            cpu_relax();
        }
    }
    println!("CPUS: Total of {} processors activated.", C::CPU_MAP.len());
}

/// Publish online status after local interrupt interface initialization so the primary core can
/// proceed with SPI routing.
pub(crate) fn publish_secondary_online(cpuid: usize) {
    ONLINE.store(cpuid + 1, Ordering::Release);
}
