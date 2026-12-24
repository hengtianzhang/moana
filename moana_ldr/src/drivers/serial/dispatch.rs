//! Select early serial port based on board type configuration.

use moa_boot::MmioRanges;
use moa_sync::InitOnce;
use moa_uapi::PhysRange;

use super::amba_pl011::Pl011Config;
use super::uart16550::Uart16550Config;
use crate::config::{LoaderConfig, SerialConfig};

pub(super) static BASE: InitOnce<usize> = InitOnce::uninit();

/// The loader initializes the UART via board-level configuration and outputs boot logs.
pub(super) trait Serial: const MmioRanges<Self> {
    /// Initialize serial port registers.
    ///
    /// # Safety
    ///
    /// The primary core must call this once with exclusive access after device mappings, power,
    /// clocks, reset and pin configuration are ready.
    /// The base address, register layout, and access width must comply with hardware requirements.
    unsafe fn init(&self);

    /// Write bytes to an initialized UART.
    ///
    /// # Safety
    ///
    /// The initialization result must be visible to the calling kernel, the device mapping must be
    /// valid, and the serial port must be exclusively held during the call.
    unsafe fn write_bytes(&self, bytes: &[u8]);
}

/// Return the physical register range of the selected UART on the board.
pub(crate) const fn mmio_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const {
        match &C::SERIAL {
            SerialConfig::Pl011(config) => Pl011Config::mmio_ranges(config),
            SerialConfig::Uart16550(config) => Uart16550Config::mmio_ranges(config),
        }
    }
}

/// Configure the selected serial port after the primary core finishes board initialization.
pub(crate) fn serial_init<C: LoaderConfig>() {
    // SAFETY: The only call site is in primary on the boot core, after Device mapping and board
    // early_init. Local IRQs are still masked. No secondary core has started. The primary core
    // exclusively owns the serial registers and BASE.
    unsafe {
        match &C::SERIAL {
            SerialConfig::Pl011(config) => config.init(),
            SerialConfig::Uart16550(config) => config.init(),
        }
    }
}

/// Write a byte to the early serial port.
///
/// # Safety
///
/// Initialization must be complete and visible to the calling kernel. During the call, device
/// mapping must be valid and the serial port must be exclusive.
pub(crate) unsafe fn serial_write_bytes<C: LoaderConfig>(bytes: &[u8]) {
    // SAFETY: The caller guarantees that initialization is complete, the mapping is valid, and the
    // console lock is held.
    unsafe {
        match &C::SERIAL {
            SerialConfig::Pl011(config) => config.write_bytes(bytes),
            SerialConfig::Uart16550(config) => config.write_bytes(bytes),
        }
    }
}
