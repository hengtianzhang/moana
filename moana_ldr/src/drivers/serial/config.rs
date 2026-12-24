//! Board-level UART configuration.

/// Common UART baud rates.
///
/// `Custom` is used for baud rates outside of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialBaudrate {
    /// 110 baud.
    B110,
    /// 300 baud.
    B300,
    /// 600 baud.
    B600,
    /// 1200 baud.
    B1200,
    /// 2400 baud.
    B2400,
    /// 4800 baud.
    B4800,
    /// 9600 baud.
    B9600,
    /// 19200 baud.
    B19200,
    /// 38400 baud.
    B38400,
    /// 57600 baud.
    B57600,
    /// 115200 baud.
    B115200,
    /// 230400 baud.
    B230400,
    /// 460800 baud.
    B460800,
    /// 921600 baud.
    B921600,
    /// 1000000 baud.
    B1000000,
    /// 1500000 baud.
    B1500000,
    /// 2000000 baud.
    B2000000,
    /// 3000000 baud.
    B3000000,
    /// 4000000 baud.
    B4000000,
    /// Arbitrary baud rate in baud.
    Custom(u32),
}

impl SerialBaudrate {
    /// Return the actual baud rate for UART divider usage.
    pub const fn hz(self) -> u32 {
        match self {
            Self::B110 => 110,
            Self::B300 => 300,
            Self::B600 => 600,
            Self::B1200 => 1200,
            Self::B2400 => 2400,
            Self::B4800 => 4800,
            Self::B9600 => 9600,
            Self::B19200 => 19200,
            Self::B38400 => 38400,
            Self::B57600 => 57600,
            Self::B115200 => 115200,
            Self::B230400 => 230400,
            Self::B460800 => 460800,
            Self::B921600 => 921600,
            Self::B1000000 => 1_000_000,
            Self::B1500000 => 1_500_000,
            Self::B2000000 => 2_000_000,
            Self::B3000000 => 3_000_000,
            Self::B4000000 => 4_000_000,
            Self::Custom(rate) => rate,
        }
    }
}

/// UART data bit count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialDataBits {
    /// 5 data bits.
    Five,
    /// 6 data bits.
    Six,
    /// 7 data bits.
    Seven,
    /// 8 data bits.
    Eight,
}

impl SerialDataBits {
    /// The WLEN field in PL011 and the data bit field in 16550 are both
    /// encoded as data bits minus 5.
    pub(super) const fn word_length(self) -> u8 {
        match self {
            Self::Five => 0,
            Self::Six => 1,
            Self::Seven => 2,
            Self::Eight => 3,
        }
    }
}

/// UART checksum mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialParity {
    /// No parity.
    None,
    /// Odd parity.
    Odd,
    /// Even parity.
    Even,
    /// Mark parity (parity bit set).
    Mark,
    /// Space parity (parity bit clear).
    Space,
}

/// Number of UART stop bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialStopBits {
    /// One stop bit.
    One,
    /// One-and-a-half stop bits; valid with five data bits on 16550.
    OnePointFive,
    /// Two stop bits.
    Two,
}

/// Serial port input clock and line configuration specified by board-level code.
#[derive(Clone, Copy, Debug)]
pub struct SerialLineConfig {
    /// The actual clock frequency fed into the UART divider, unit is Hz.
    pub clock_hz: u32,
    /// Target baud rate.
    pub baudrate: SerialBaudrate,
    /// Number of data bits.
    pub data_bits: SerialDataBits,
    /// Verification method.
    pub parity: SerialParity,
    /// Stop bits.
    pub stop_bits: SerialStopBits,
}

/// UART transmit polling budget. Early startup lacks a timer service. Each wait uses a fixed number
/// of state register reads.
const TX_SPIN_BUDGET: usize = 10_000_000;

/// Bounded polling send state. Returns `true` when ready, `false` when budget exhausted.
#[inline(always)]
pub(super) fn wait_tx_ready(ready: impl Fn() -> bool) -> bool {
    for _ in 0..TX_SPIN_BUDGET {
        if ready() {
            return true;
        }
        moa_barrier::cpu_relax();
    }
    false
}
