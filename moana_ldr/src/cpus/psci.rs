//! PSCI version query and core startup invocation in the loader.

use moa_boot::{PsciConduit, PsciFunction};

use crate::config::LoaderConfig;

/// Invoke the call channel configured by board type to query PSCI firmware, print the version and
/// channel if the version is at least 0.2.
pub(crate) fn psci_init<C: LoaderConfig>() {
    let conduit = C::PSCI_CONDUIT;
    let method = conduit.as_str();
    // SAFETY: Using the firmware channel specified by the board, PSCI_VERSION queries only the
    // version, with all other parameters set to zero.
    let version = unsafe { conduit.validate_version() }.unwrap_or_else(|status| {
        assert!(status >= 0, "PSCI_VERSION via {method} failed: {status}");
        let major = status >> 16;
        let minor = status & i32::from(u16::MAX);
        panic!(
            "PSCI {major}.{minor} via {method} is unsupported, expected a version of at least 0.2"
        );
    });
    let major = version >> 16;
    let minor = version & u32::from(u16::MAX);
    println!("PSCI firmware: version={major}.{minor}, conduit={method}");
}

/// Call `PSCI CPU_ON` to start a specified core, returning firmware status
/// code. Zero indicates success.
///
/// # Safety
///
/// Firmware must support the selected call channel. The target core must be in a disabled state,
/// and the entry physical address must conform to PSCI conventions.
/// The initiator must have already prepared shared memory and resources referenced by `context`.
/// Upon target core entry, it must participate in cache coherence.
pub(super) unsafe fn cpu_on(
    conduit: PsciConduit,
    affinity: u64,
    entry: usize,
    context: usize,
) -> i32 {
    // SAFETY: The caller guarantees the PSCI channel, target core, entry, and context are valid.
    unsafe { conduit.invoke(PsciFunction::On, affinity, entry as u64, context as u64) }
}
