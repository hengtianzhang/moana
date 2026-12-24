//! Use root task startup information and prepare empty slot holder objects, mappings, and threads
//! held by the caller.

use core::ptr;

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{
    self, CAP_ADDRESS_BITS, Cap, CapData, CapPath, CapRights, Error, FpContext, Frame, ObjectType,
    SchedContext, SchedContextFlags, SchedParams, Tcb, TcbConfig, Untyped, UntypedOp, VSpace,
    VmAttributes,
};
use moana_std::ipc::Badge;
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::{TimeNs, msec_to_nsec};

/// Read the startup information of this core's root task.
///
/// # Safety
///
/// Boot parameters must point to the kernel-provided `RootBootInfo`, and the header and trailing
/// table remain valid throughout program execution.
pub unsafe fn boot_info() -> &'static RootBootInfo {
    // SAFETY: The caller guarantees that the startup parameters point to a valid BootInfo pointer
    // received by this root task.
    unsafe { &*ptr::with_exposed_provenance(bootarg()) }
}

/// Convert milliseconds to nanoseconds used by scheduling configuration.
/// Saturate on out-of-range values.
pub const fn millis(value: u64) -> TimeNs {
    TimeNs::from(msec_to_nsec(value))
}

/// Exclusive startup resources for the root thread.
#[derive(Debug)]
pub struct Setup {
    /// Startup information for the current root task.
    pub info: &'static RootBootInfo,
    /// Table mapping startup memory to untyped capability.
    pub memory: &'static [BootMemory],
    /// Private memory as a source of allocation.
    pub private: Cap<Untyped>,
    /// Direct path from root `CNode` for `Retype`.
    pub root: CapPath,
    next: u64,
}

impl Setup {
    /// Allocate starting from the first empty slot delivered by the caller.
    ///
    /// # Panics
    ///
    /// Triggers when private RAM is not present in the boot information.
    ///
    /// # Safety
    ///
    /// The `info` must contain the valid startup trailing table of the root task. The caller must
    /// exclusively hold the specified slot and `IPC buffer`.
    pub unsafe fn new(info: &'static RootBootInfo, first_free_slot: u64) -> Self {
        // SAFETY: The caller guarantees that the startup memory trailing table and header remain
        // valid throughout the example.
        let memory = unsafe { info.memory() };
        let private = memory
            .iter()
            .filter(|entry| entry.kind == BootMemoryKind::Private)
            .max_by_key(|entry| entry.range.end.value() - entry.range.start.value())
            .expect("private RAM");
        Self {
            info,
            memory,
            private: Cap::from(private.slot),
            root: CapPath { root: Cap::from(InitialCap::RootCNode.value()), index: 0, depth: 0 },
            next: first_free_slot,
        }
    }

    /// Return the first empty slot after allocation.
    pub const fn next_slot(&self) -> u64 {
        self.next
    }

    /// Keep consecutive empty slots and return the first slot number.
    ///
    /// # Panics
    ///
    /// Triggered when capability slot is insufficient.
    pub const fn slots(&mut self, count: u64) -> u64 {
        let first = self.next;
        let limit = 1 << self.info.cnode_radix;
        assert!(
            first <= limit && count <= limit - first,
            "QEMU example ran out of capability slots"
        );
        self.next += count;
        first
    }

    /// Parse the specified slot in the root `CNode`.
    pub const fn path(&self, index: u64) -> CapPath {
        CapPath { root: self.root.root, index, depth: CAP_ADDRESS_BITS }
    }

    /// Derive an Endpoint or Notification capability with badge.
    ///
    /// # Panics
    ///
    /// Triggered when derivation fails.
    ///
    /// # Safety
    ///
    /// Source capability must support badge. The caller must exclusively hold the target empty slot
    /// and the root thread IPC buffer.
    pub unsafe fn badge<T>(&mut self, source: Cap<T>, rights: CapRights, badge: u64) -> Cap<T> {
        let slot = self.slots(1);
        // SAFETY: Caller-living source capability, target slot is retained by this Setup.
        unsafe {
            cap::cnode_mint(
                &self.path(slot),
                &self.path(source.value()),
                rights,
                CapData::badge(Badge::from(badge)),
            )
        }
        .expect("mint badged capability");
        Cap::from(slot)
    }

    /// Address space of the root task.
    pub const fn vspace() -> Cap<VSpace> {
        Cap::from(InitialCap::RootVSpace.value())
    }

    /// Derive a single private object. The type parameter must correspond to `kind`.
    ///
    /// # Panics
    ///
    /// Triggered when object creation fails.
    ///
    /// # Safety
    ///
    /// The caller must exclusively own the slot, memory capability, and root thread IPC buffer
    /// managed by this Setup.
    pub unsafe fn object<T>(&mut self, kind: ObjectType, argument: u64) -> Cap<T> {
        // SAFETY: Caller owns the source capability and the target empty slot.
        let slot = unsafe { self.retype(self.private, kind, argument, 1) };
        Cap::from(slot)
    }

    /// Create objects from a specified untyped batch and return the index of the first slot.
    ///
    /// # Panics
    ///
    /// Triggered when slot is insufficient or retype fails.
    ///
    /// # Safety
    ///
    /// The root thread must exclusively own the untyped source, the target empty
    /// slot, and the IPC buffer.
    pub unsafe fn retype(
        &mut self,
        source: Cap<Untyped>,
        kind: ObjectType,
        argument: u64,
        count: u64,
    ) -> u64 {
        let slot = self.slots(count);
        // SAFETY: Caller-living source capability, target slot retained from this Setup.
        unsafe { cap::untyped_retype(source, kind, argument, &self.root, slot, count, 0) }
            .expect("allocate object");
        slot
    }

    /// Derives from Untyped and maps a contiguous 4 KiB writable page.
    ///
    /// # Panics
    ///
    /// Triggers when allocation, installation of page table, or mapping fails.
    ///
    /// # Safety
    ///
    /// The target address range must be empty. The caller must exclusively hold the source
    /// capability, slot, and IPC buffer.
    pub unsafe fn map_pages(
        &mut self,
        source: Cap<Untyped>,
        mut address: u64,
        mut count: u64,
        attrs: VmAttributes,
    ) {
        let vspace = Self::vspace();
        let rights = CapRights::READ | CapRights::WRITE;
        // SAFETY: The caller retains the full address range. The source Untyped and capability
        // slots are managed by the current thread.
        unsafe {
            while count != 0 {
                let batch = count.min(UntypedOp::MAX_OBJECTS);
                let first = self.retype(source, ObjectType::Page4K, 0, batch);
                for slot in first..first + batch {
                    self.map(Cap::from(slot), vspace, address, rights, attrs);
                    address += u64::SZ_4K;
                }
                count -= batch;
            }
        }
    }

    /// Map Frame, on-demand install missing lower-level page tables.
    ///
    /// # Panics
    ///
    /// Fired when mapping cannot be installed.
    ///
    /// # Safety
    ///
    /// The target address must be null, and the root thread must exclusively hold the relevant
    /// capability and page table.
    pub unsafe fn map(
        &mut self,
        frame: Cap<Frame>,
        vspace: Cap<VSpace>,
        address: u64,
        rights: CapRights,
        attrs: VmAttributes,
    ) {
        // SAFETY: The caller retains idle address ranges and holds the root thread's IPC buffer.
        unsafe {
            loop {
                match cap::page_map(frame, vspace, address, rights, attrs) {
                    Ok(()) => return,
                    Err(Error::FailedLookup { .. }) => {
                        let table = self.object(ObjectType::PageTable, 0);
                        cap::page_table_map(table, vspace, address).expect("map page table");
                    },
                    Err(error) => panic!("map frame at {address:#x}: {error}"),
                }
            }
        }
    }

    /// Allocate a 4 KiB page for the root task, readable and writable, not executable.
    ///
    /// # Panics
    ///
    /// Triggers when allocation or mapping fails.
    ///
    /// # Safety
    ///
    /// The specified page must be empty, and the caller exclusively holds the root thread resources
    /// managed by this Setup.
    pub unsafe fn page(&mut self, address: u64) -> Cap<Frame> {
        // SAFETY: The caller guarantees that the target page is empty. The source Frame is
        // allocated from here.
        unsafe {
            let frame = self.object(ObjectType::Page4K, 0);
            self.map(
                frame,
                Self::vspace(),
                address,
                CapRights::READ | CapRights::WRITE,
                VmAttributes::UXN,
            );
            frame
        }
    }

    /// Allocate a separate thread stack and populate the thread configuration
    /// in the root address space.
    ///
    /// # Panics
    ///
    /// Triggers when stack allocation or mapping fails.
    ///
    /// # Safety
    ///
    /// The stack region must be empty and at least one page in size, and the entry point must
    /// conform to the Rust ABI, with parameters passed via x0.
    pub unsafe fn thread_config(
        &mut self,
        stack: u64,
        pages: u64,
        entry: u64,
        arg0: u64,
    ) -> TcbConfig {
        // SAFETY: The caller retained exclusive stack pages for this thread.
        unsafe { self.map_pages(self.private, stack, pages, VmAttributes::UXN) };
        TcbConfig {
            cnode: self.root.root,
            cnode_data: CapData::from(0),
            vspace: Self::vspace(),
            ipc_buffer: 0,
            buffer_frame: Cap::from(InitialCap::IpcBufferFrame.value()),
            sp: stack + pages * u64::SZ_4K,
            pc: entry,
            arg0,
        }
    }

    /// Allocate and bind the FP context for a normal thread.
    ///
    /// # Panics
    ///
    /// Triggers when allocation or binding fails.
    ///
    /// # Safety
    ///
    /// The thread must be in a suspended state and not yet bound to an FP context.
    pub unsafe fn bind_fp(&mut self, thread: Cap<Tcb>) -> Cap<FpContext> {
        // SAFETY: The caller guarantees that the thread can receive a fresh FP context.
        unsafe {
            let fp = self.object(ObjectType::FpContext, 0);
            cap::fp_context_bind(fp, thread).expect("bind FP context");
            fp
        }
    }

    /// Allocate and bind a 1 ms round-robin time slice.
    ///
    /// # Panics
    ///
    /// Triggers when allocation, configuration, or binding fails.
    ///
    /// # Safety
    ///
    /// The thread must be in a suspended state and have not yet been bound to a scheduling context.
    pub unsafe fn bind_timeslice(&mut self, thread: Cap<Tcb>) -> Cap<SchedContext> {
        // SAFETY: The caller guarantees that the thread can receive the newly
        // allocated scheduling context.
        unsafe {
            let sc = self.object(ObjectType::SchedContext, 2);
            let timeslice = millis(1);
            cap::sched_control_configure(
                Cap::from(InitialCap::SchedControl.value()),
                sc,
                &SchedParams {
                    budget: timeslice,
                    period: timeslice,
                    extra_refills: 0,
                    badge: Badge::from(0),
                    flags: SchedContextFlags::empty(),
                },
            )
            .expect("configure timeslice");
            cap::sched_context_bind(sc, thread.into()).expect("bind timeslice");
            sc
        }
    }
}
