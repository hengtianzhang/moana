//! Map the coordination page of the first shared memory interval preserved in the example.

use core::sync::atomic::AtomicU64;
use core::{ptr, slice};

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{self, Cap, CapRights, ObjectType, VmAttributes};
use moana_std::moa::sizes::Sizes;

use super::Setup;

/// Acquire the coordination page from the first shared region retained in the boot configuration.
///
/// # Panics
///
/// Triggered when the shared region is missing or Frame cannot be derived.
///
/// # Safety
///
/// The first shared region must be exclusively owned by the example, and physical pages are already
/// zeroed prior to participation in core startup.
/// Each core accesses under a unified shared attribute. During invocation, the root thread
/// exclusively holds the target virtual address and allocation slot.
pub unsafe fn shared_page(setup: &mut Setup, address: usize) -> &'static [AtomicU64] {
    let region = setup
        .memory
        .iter()
        .find(|region| region.kind == BootMemoryKind::Shared)
        .expect("shared coordination region");
    let slot = setup.slots(1);
    // SAFETY: The caller ensures this frame is not occupied by any other
    // usage of Retype or mapping.
    unsafe {
        cap::untyped_retype(Cap::from(region.slot), ObjectType::Page4K, 0, &setup.root, slot, 1, 0)
            .expect("retype shared coordination page");
        setup.map(
            Cap::from(slot),
            Setup::vspace(),
            address as u64,
            CapRights::READ | CapRights::WRITE,
            VmAttributes::UXN,
        );
        let page = ptr::with_exposed_provenance(address);
        slice::from_raw_parts(page, usize::SZ_4K / size_of::<AtomicU64>())
    }
}
