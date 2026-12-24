//! PL011 and fixed baud rate SBSA UART.

use moa_align::is_aligned;
use moa_boot::{MmioRanges, const_mmio_table};
use moa_mmio::{readl, writel};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::config::{self, SerialBaudrate};
use super::dispatch::{BASE, Serial};
use crate::mmap::phys_to_device_virt;

const UART_DR: usize = 0x00;
const UART_FR: usize = 0x18;
const UART_IBRD: usize = 0x24;
const UART_FBRD: usize = 0x28;
const UART_LCRH: usize = 0x2c;
const UART_CR: usize = 0x30;
const UART_IMSC: usize = 0x38;

const FR_TXFF: u32 = 1 << 5;

const LCRH_FEN: u32 = 1 << 4;
const LCRH_WLEN_8: u32 = 3 << 5;

const CR_UARTEN: u32 = 1 << 0;
const CR_TXE: u32 = 1 << 8;
const CR_RXE: u32 = 1 << 9;
const CR_RTS: u32 = 1 << 11;

const FRACTION_SCALE: u64 = 1 << 6;

#[derive(Clone, Copy, Debug)]
struct BaudDivisors {
    integer: u16,
    fraction: u8,
}

/// PL011 or SBSA UART configuration accessed via 32-bit MMIO.
#[derive(Clone, Copy, Debug)]
pub struct Pl011Config {
    phys: PhysAddr,
    divisors: Option<BaudDivisors>,
}

impl Pl011Config {
    /// Create an 8N1 PL011 using a physical MMIO base address, input clock (Hz), and baud rate.
    ///
    /// # Panics
    ///
    /// Triggered when the baud rate is zero or the divider exceeds the register range.
    pub const fn new(phys: PhysAddr, clock_hz: u32, baudrate: SerialBaudrate) -> Self {
        let baudrate = baudrate.hz() as u64;
        assert!(baudrate != 0, "PL011 baudrate must be nonzero");
        // Multiply the division factor by 64, then round to the nearest integer. Fractional parts
        // are naturally carried over to the integer division factor.
        let scaled = (4 * clock_hz as u64 + baudrate / 2) / baudrate;
        let integer = scaled / FRACTION_SCALE;
        assert!(integer != 0 && integer <= u16::MAX as u64, "invalid PL011 clock/baudrate divisor");
        let [low, high, ..] = integer.to_le_bytes();
        let fraction = (scaled % FRACTION_SCALE).to_le_bytes()[0];
        let divisors = BaudDivisors { integer: u16::from_le_bytes([low, high]), fraction };
        Self { phys, divisors: Some(divisors) }
    }

    /// Create a fixed-configuration SBSA UART configured with platform-defined lines and baud rate.
    pub const fn new_sbsa(phys: PhysAddr) -> Self {
        Self { phys, divisors: None }
    }
}

const impl MmioRanges<Self> for Pl011Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        assert!(is_aligned(config.phys.value(), u64::SZ_4), "PL011 base must be 4-byte aligned");
        const_mmio_table(&[&[PhysRange::from(config.phys, u64::SZ_4K)]])
    }
}

impl Serial for Pl011Config {
    /// Mask UART interrupts, configure PL011 divider, 8N1, and FIFO. SBSA mode
    /// retains platform configuration.
    ///
    /// # Safety
    ///
    /// Call only after the loader's primary core has entered Rust. The base must be four-byte
    /// aligned.
    /// The loader's Device mapping must cover the registers used by this UART.
    /// The caller must ensure the device is powered, reset is released, clocks and pins are
    /// configured, and register access is exclusive.
    unsafe fn init(&self) {
        // SAFETY: The caller guarantees that the loader has completed Device mapping, and all
        // accessed registers support 32-bit access.
        unsafe {
            let base = phys_to_device_virt(self.phys);
            BASE.set(base);
            writel(base + UART_IMSC, 0);
            let Some(divisors) = &self.divisors else {
                return;
            };

            writel(base + UART_CR, 0);
            writel(base + UART_IBRD, u32::from(divisors.integer));
            writel(base + UART_FBRD, u32::from(divisors.fraction));
            // On LCRH write, both IBRD and FBRD are latched.
            writel(base + UART_LCRH, LCRH_WLEN_8 | LCRH_FEN);
            writel(base + UART_CR, CR_UARTEN | CR_TXE | CR_RXE | CR_RTS);
        }
    }

    /// Submit bytes verbatim. Skip the current byte when FIFO space timeout occurs, and continue
    /// processing subsequent bytes.
    ///
    /// # Safety
    ///
    /// Device must be successfully initialized beforehand. During the call, the mapping must remain
    /// valid, and the caller must have exclusive access to the registers.
    unsafe fn write_bytes(&self, bytes: &[u8]) {
        // SAFETY: The caller guarantees that initialization is complete and the Device mapping is
        // valid. FR and DR support 32-bit access.
        unsafe {
            let base = *BASE.get_ref();
            for &byte in bytes {
                if config::wait_tx_ready(|| readl(base + UART_FR) & FR_TXFF == 0) {
                    writel(base + UART_DR, u32::from(byte));
                }
            }
        }
    }
}
