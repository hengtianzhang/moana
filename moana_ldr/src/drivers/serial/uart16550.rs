//! 16550-compatible MMIO UART.

use moa_align::is_aligned;
use moa_boot::{MmioRanges, const_mmio_table};
use moa_mmio::{readb, readl, readw, writeb, writel, writew};
use moa_uapi::{PhysAddr, PhysRange};

use super::config::{self, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits};
use super::dispatch::{BASE, Serial};
use crate::mmap::phys_to_device_virt;

const UART_THR: usize = 0;
const UART_IER: usize = 1;
const UART_FCR: usize = 2;
const UART_LCR: usize = 3;
const UART_LSR: usize = 5;
const UART_SCR: usize = 7;

const LSR_THRE: u8 = 1 << 5;

const LCR_STOP_2: u8 = 1 << 2;
const LCR_PARITY_ENABLE: u8 = 1 << 3;
const LCR_PARITY_EVEN: u8 = 1 << 4;
const LCR_PARITY_STICK: u8 = 1 << 5;
const LCR_DLAB: u8 = 1 << 7;

const FCR_ENABLE: u8 = 1 << 0;
const FCR_RX_RESET: u8 = 1 << 1;
const FCR_TX_RESET: u8 = 1 << 2;
const FCR_TRIGGER_14: u8 = 3 << 6;

/// Bus access width of the 16550 registers, with register values located in the low 8 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uart16550IoWidth {
    /// 8-bit access.
    Byte,
    /// 16-bit access.
    HalfWord,
    /// 32-bit access.
    Word,
}

/// 16550 register layout corresponding to the device tree's `reg-offset`,
/// `reg-shift`, and `reg-io-width`.
#[derive(Clone, Copy, Debug)]
pub struct Uart16550Registers {
    /// Byte offset from the start of the MMIO window to the first register.
    pub offset: usize,
    /// Number of left shifts when converting register index to byte offset.
    pub shift: u32,
    /// Bus access width used when reading or writing each register.
    pub width: Uart16550IoWidth,
}

/// Programmable 16550-compatible UART configuration.
#[derive(Clone, Copy, Debug)]
pub struct Uart16550Config {
    phys: PhysAddr,
    shift: u32,
    width: Uart16550IoWidth,
    divisor: u16,
    lcr: u8,
}

impl Uart16550Config {
    /// Create a UART using physical MMIO base address, register layout, input clock,
    /// baud rate, and line format.
    ///
    /// # Panics
    ///
    /// Triggers when the first register address overflow, baud rate is zero, frequency division is
    /// out of range, or line format is not supported.
    pub const fn new(
        phys: PhysAddr,
        registers: &Uart16550Registers,
        config: &SerialLineConfig,
    ) -> Self {
        Self {
            phys: PhysAddr::from(phys.value().strict_add(registers.offset as u64)),
            shift: registers.shift,
            width: registers.width,
            divisor: divisor(config),
            lcr: line_control(config),
        }
    }

    #[inline(always)]
    unsafe fn read_reg(&self, base: usize, index: usize) -> u8 {
        let addr = base + (index << self.shift);
        // SAFETY: The caller guarantees that the registers at this address support
        // the selected access width.
        unsafe {
            match self.width {
                Uart16550IoWidth::Byte => readb(addr),
                Uart16550IoWidth::HalfWord => readw(addr).to_le_bytes()[0],
                Uart16550IoWidth::Word => readl(addr).to_le_bytes()[0],
            }
        }
    }

    #[inline(always)]
    unsafe fn write_reg(&self, base: usize, index: usize, value: u8) {
        let addr = base + (index << self.shift);
        // SAFETY: The caller guarantees that the registers at this address support
        // the selected access width.
        unsafe {
            match self.width {
                Uart16550IoWidth::Byte => writeb(addr, value),
                Uart16550IoWidth::HalfWord => writew(addr, u16::from(value)),
                Uart16550IoWidth::Word => writel(addr, u32::from(value)),
            }
        }
    }
}

const impl MmioRanges<Self> for Uart16550Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        // The window extends from the first register to the last bus byte of
        // the scratch register SCR.
        let stride = 1u64.strict_shl(config.shift);
        let width = match config.width {
            Uart16550IoWidth::Byte => size_of::<u8>(),
            Uart16550IoWidth::HalfWord => size_of::<u16>(),
            Uart16550IoWidth::Word => size_of::<u32>(),
        } as u64;
        assert!(
            is_aligned(config.phys.value(), width) && stride >= width,
            "16550 register base and stride must be aligned to the access width"
        );
        let size = (UART_SCR as u64).strict_mul(stride).strict_add(width);
        const_mmio_table(&[&[PhysRange::from(config.phys, size)]])
    }
}

impl Serial for Uart16550Config {
    /// Mask UART interrupts, configure baud rate, line, and FIFO.
    ///
    /// # Safety
    ///
    /// Call only after the primary core has entered Rust in the loader. Device mappings must cover
    /// the registers. The register layout and access widths must match the hardware. The caller
    /// must have exclusive access to the device, with clocks and pins ready, power on, reset
    /// released and the line control register writable.
    unsafe fn init(&self) {
        // SAFETY: The caller guarantees that the device mapping, register layout,
        // and access width are valid.
        unsafe {
            let base = phys_to_device_virt(self.phys);
            BASE.set(base);

            // First clear DLAB to ensure the written value is IER.
            let lcr = self.read_reg(base, UART_LCR);
            self.write_reg(base, UART_LCR, lcr & !LCR_DLAB);
            self.write_reg(base, UART_IER, 0);

            // After setting DLAB, the THR and IER offsets access the low and high bytes of the
            // divisor, respectively.
            self.write_reg(base, UART_LCR, LCR_DLAB);
            let [low, high] = self.divisor.to_le_bytes();
            self.write_reg(base, UART_THR, low);
            self.write_reg(base, UART_IER, high);
            // Write the line format and clear DLAB, then enable and reset FIFO.
            self.write_reg(base, UART_LCR, self.lcr);
            self.write_reg(
                base,
                UART_FCR,
                FCR_ENABLE | FCR_RX_RESET | FCR_TX_RESET | FCR_TRIGGER_14,
            );
        }
    }

    /// Submit bytes verbatim. On timeout waiting for transmit register readiness, skip the current
    /// byte and proceed to the next.
    ///
    /// # Safety
    ///
    /// Device must be successfully initialized beforehand. During the call, the mapping must remain
    /// valid, and the caller must have exclusive access to the registers.
    unsafe fn write_bytes(&self, bytes: &[u8]) {
        // SAFETY: The caller holds a valid device mapping. Upon successful initialization, the base
        // address is valid and DLAB is cleared.
        unsafe {
            let base = *BASE.get_ref();
            for &byte in bytes {
                if config::wait_tx_ready(|| self.read_reg(base, UART_LSR) & LSR_THRE != 0) {
                    self.write_reg(base, UART_THR, byte);
                }
            }
        }
    }
}

const fn line_control(config: &SerialLineConfig) -> u8 {
    let five_bits = matches!(config.data_bits, SerialDataBits::Five);
    let stop = match config.stop_bits {
        SerialStopBits::One => 0,
        SerialStopBits::OnePointFive => {
            assert!(five_bits, "16550 requires 5 data bits with 1.5 stop bits");
            LCR_STOP_2
        },
        SerialStopBits::Two => {
            assert!(!five_bits, "16550 uses 1.5 stop bits with 5 data bits");
            LCR_STOP_2
        },
    };
    let parity = match config.parity {
        SerialParity::None => 0,
        SerialParity::Odd => LCR_PARITY_ENABLE,
        SerialParity::Even => LCR_PARITY_ENABLE | LCR_PARITY_EVEN,
        SerialParity::Mark => LCR_PARITY_ENABLE | LCR_PARITY_STICK,
        SerialParity::Space => LCR_PARITY_ENABLE | LCR_PARITY_EVEN | LCR_PARITY_STICK,
    };
    config.data_bits.word_length() | stop | parity
}

const fn divisor(config: &SerialLineConfig) -> u16 {
    let baudrate = config.baudrate.hz() as u64;
    assert!(baudrate != 0, "16550 baudrate must be nonzero");
    let divisor = (config.clock_hz as u64) / (16 * baudrate);
    assert!(divisor != 0 && divisor <= u16::MAX as u64, "invalid 16550 clock/baudrate divisor");
    let [low, high, ..] = divisor.to_le_bytes();
    u16::from_le_bytes([low, high])
}
