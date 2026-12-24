//! ITS table memory allocation and base register.

use core::ptr;

use moa_align::align_up;
use moa_boot::PAGE_SIZE;
use moa_mmio::{readq_relaxed, writeq_relaxed};
use moa_sizes::Sizes;
use moa_uapi::PhysRange;

use crate::arch::clean_device_tables;
use crate::config::LoaderConfig;

pub(super) const VALID: u64 = 1 << 63;
const INDIRECT: u64 = 1 << 62;
const PAGE_SIZE_MASK: u64 = 3 << 8;
const BASER_READ_ONLY: u64 = (7 << 56) | (31 << 48);
const BASER_ATTRIBUTES: u64 = (7 << 59) | (7 << 53) | (3 << 10);
const L1_ENTRY_BYTES: u64 = 8;

pub(super) struct TableRam<'a> {
    space: &'a PhysRange,
    next: u64,
}

impl<'a> TableRam<'a> {
    pub(super) const fn new(space: &'a PhysRange) -> Self {
        Self { space, next: space.start.value() }
    }

    pub(super) const fn used(&self) -> PhysRange {
        PhysRange::new(self.space.start.value(), align_up(self.next, PAGE_SIZE))
    }

    pub(super) unsafe fn allocate(&mut self, bytes: u64, align: u64, limit: u64) -> u64 {
        let start = align_up(self.next.max(align), align);
        let end = start + bytes;
        assert!(
            end <= self.space.end.value().min(limit),
            "out of ITS table RAM ({bytes:#x} bytes, alignment {align:#x})"
        );
        self.next = end;
        // SAFETY: The newly allocated dedicated memory is exclusively owned by the loader and
        // maintained with identity mapping.
        unsafe { ptr::write_bytes(start as *mut u8, 0, usize::try_from(bytes).unwrap()) };
        start
    }
}

pub(super) struct Baser {
    register: usize,
    page_bytes: u64,
    page_field: u64,
    entry_bytes: u64,
    descriptor: u64,
}

impl Baser {
    pub(super) unsafe fn probe(register: usize) -> Self {
        // SAFETY: ITS is frozen, BASER is writable.
        let value = unsafe {
            let descriptor = readq_relaxed(register) & BASER_READ_ONLY;
            writeq_relaxed(register, descriptor | 2 << 8);
            readq_relaxed(register)
        };
        let page_field = (value & PAGE_SIZE_MASK) >> 8;
        let page_bytes = match page_field {
            0 => u64::SZ_4K,
            1 => u64::SZ_16K,
            2 => u64::SZ_64K,
            _ => panic!("invalid GITS_BASER page size"),
        };
        Self {
            register,
            page_bytes,
            page_field,
            entry_bytes: ((value >> 48) & 31) + 1,
            descriptor: value & BASER_READ_ONLY,
        }
    }

    pub(super) unsafe fn install<C: LoaderConfig>(
        &self,
        ram: &mut TableRam<'_>,
        entries: u64,
        sparse_ids: impl Iterator<Item = u32>,
        device_table: bool,
    ) {
        let per_page = self.page_bytes / self.entry_bytes;
        let direct_pages = entries.div_ceil(per_page);
        // SAFETY: ITS is idle. The retained page tables are written only by the loader.
        unsafe {
            let indirect = device_table
                && direct_pages > 1
                && self.has_indirect()
                && (direct_pages * L1_ENTRY_BYTES).div_ceil(self.page_bytes) <= 256;
            let pages = if indirect {
                (direct_pages * L1_ENTRY_BYTES).div_ceil(self.page_bytes)
            } else {
                direct_pages
            };
            assert!((1..=256).contains(&pages), "ITS BASER table is too large");
            let bytes = pages * self.page_bytes;
            let limit = if self.page_field == 2 { 1 << 52 } else { 1 << 48 };
            let base = ram.allocate(bytes, self.page_bytes, limit);
            if indirect {
                self.populate_indirect::<C>(ram, base, sparse_ids, per_page);
            }
            clean_device_tables::<C>(&PhysRange::new(base, base + bytes));
            let address = (base & ((1 << 48) - 1)) | ((base >> 48) << 12);
            let value = VALID
                | address
                | (self.page_field << 8)
                | (pages - 1)
                | if indirect { INDIRECT } else { 0 };
            program_base(self.register, value | self.descriptor, BASER_ATTRIBUTES, 59);
        }
    }

    unsafe fn has_indirect(&self) -> bool {
        // SAFETY: BASER not taking effect. Indirect bit can be detected.
        unsafe {
            writeq_relaxed(self.register, self.descriptor | INDIRECT | self.page_field << 8);
            readq_relaxed(self.register) & INDIRECT != 0
        }
    }

    unsafe fn populate_indirect<C: LoaderConfig>(
        &self,
        ram: &mut TableRam<'_>,
        base: u64,
        ids: impl Iterator<Item = u32>,
        per_page: u64,
    ) {
        for id in ids {
            let page = u64::from(id) / per_page;
            let entry = (base + page * L1_ENTRY_BYTES) as *mut u64;
            // SAFETY: The device number has been accounted for in the primary table length. The
            // hardware has not yet accessed these pages.
            unsafe {
                if entry.read() == 0 {
                    let leaf = ram.allocate(self.page_bytes, self.page_bytes, 1 << 52);
                    clean_device_tables::<C>(&PhysRange::new(leaf, leaf + self.page_bytes));
                    entry.write((VALID | leaf).to_le());
                }
            }
        }
    }
}

/// Write table base address and verify the layout and memory attributes read back.
pub(super) unsafe fn program_base(register: usize, value: u64, attributes: u64, inner_shift: u32) {
    // SAFETY: The caller guarantees that the table register is writable and the corresponding
    // hardware table has been published.
    unsafe {
        let inner = 1 << inner_shift;
        writeq_relaxed(register, value | inner);
        let actual = readq_relaxed(register);
        assert_eq!(actual & !attributes, value, "ITS/GICR table layout readback");
        assert!(
            actual & (7 << inner_shift) <= inner || actual & (3 << 10) != 0,
            "non-shareable GIC table is cacheable"
        );
    }
}
