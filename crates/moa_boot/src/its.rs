// SPDX-License-Identifier: Apache-2.0
//! ITS registers, startup record, and command format.

use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

/// GICR's LPI attribute table base register.
pub const GICR_PROPBASER: usize = 0x70;
/// GICR's LPI pending table base address register.
pub const GICR_PENDBASER: usize = 0x78;
/// Physical LPI enable bit in GICR.
pub const GICR_ENABLE_LPIS: u32 = 1;
/// Declare the pending table is zeroed.
pub const GICR_PENDBASER_PTZ: u64 = 1 << 62;

/// ITS control register.
pub const GITS_CTLR: usize = 0;
/// ITS hardware capability register.
pub const GITS_TYPER: usize = 0x08;
/// ITS command queue base register.
pub const GITS_CBASER: usize = 0x80;
/// ITS command queue write position register.
pub const GITS_CWRITER: usize = 0x88;
/// ITS command queue read position register.
pub const GITS_CREADR: usize = 0x90;
/// The first offset of the ITS hardware table base register.
pub const GITS_BASER: usize = 0x100;
/// Number of ITS hardware table base registers.
pub const GITS_BASER_COUNT: usize = 8;
/// ITS enable bit.
pub const GITS_ENABLE: u32 = 1;
/// ITS immediate disable bit.
pub const GITS_IMMEDIATE_DISABLE: u32 = 1 << 1;
/// ITS static state bit.
pub const GITS_QUIESCENT: u32 = 1 << 31;
/// Bits of the base register.
pub const GITS_TABLE_VALID: u64 = 1 << 63;

/// Number of collections internal to the ITS.
pub const fn its_hardware_collections(typer: u64) -> usize {
    ((typer >> 24) & 0xff) as usize
}

/// Recovery record for active ITS.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootIts {
    /// ITS MMIO physical base address.
    pub base: PhysAddr,
    /// Number of bytes in the internal Collection recovery command at the queue head.
    pub restore_bytes: u64,
}

impl BootIts {
    /// Boot record size.
    pub const BYTES: u32 = 16;

    /// ITS register window size.
    pub const MMIO_BYTES: u64 = u64::SZ_128K;

    /// ITS register window.
    #[inline]
    pub const fn mmio(&self) -> PhysRange {
        PhysRange::from(self.base, Self::MMIO_BYTES)
    }
}

const _: () = assert!(size_of::<BootIts>() == BootIts::BYTES as usize);

/// Little-endian record in the ITS command queue.
#[derive(Debug)]
#[repr(transparent)]
pub struct ItsCommand([u64; 4]);

impl ItsCommand {
    /// Number of bytes occupied by a queue for a single command.
    pub const BYTES: u64 = size_of::<Self>() as u64;

    /// Encode command record.
    #[inline(always)]
    pub fn new(command: u64, argument: u64, target: u64) -> Self {
        Self([command, argument, target, 0].map(u64::to_le))
    }

    /// Bind the Collection to the target redistributor.
    #[inline(always)]
    pub fn map_collection(collection: u64, target: u64) -> Self {
        Self::new(0x09, 0, (1 << 63) | target | collection)
    }

    /// Evict the LPI configuration cache for target Collection.
    #[inline(always)]
    pub fn invalidate_collection(collection: u64) -> Self {
        Self::new(0x0d, 0, collection)
    }

    /// Synchronize operations targeting the redistributor.
    #[inline(always)]
    pub fn sync(target: u64) -> Self {
        Self::new(0x05, 0, target)
    }
}
