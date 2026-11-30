//! 板级串口配置。

/// 常用 UART 波特率。
///
/// `Custom` 用于列表之外的波特率。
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
    /// 返回实际波特率，供 UART 分频器使用。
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

/// UART 数据位数。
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
    /// PL011 的 WLEN 和 16550 的数据位字段均以数据位数减 5 编码。
    pub(super) const fn word_length(self) -> u8 {
        match self {
            Self::Five => 0,
            Self::Six => 1,
            Self::Seven => 2,
            Self::Eight => 3,
        }
    }
}

/// UART 校验方式。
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

/// UART 停止位数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialStopBits {
    /// One stop bit.
    One,
    /// One-and-a-half stop bits; valid with five data bits on 16550.
    OnePointFive,
    /// Two stop bits.
    Two,
}

/// 由板级代码指定的串口输入时钟和线路配置。
#[derive(Clone, Copy, Debug)]
pub struct SerialLineConfig {
    /// 实际送入串口分频器的时钟频率，单位为 Hz。
    pub clock_hz: u32,
    /// 目标波特率。
    pub baudrate: SerialBaudrate,
    /// 数据位数。
    pub data_bits: SerialDataBits,
    /// 校验方式。
    pub parity: SerialParity,
    /// 停止位数。
    pub stop_bits: SerialStopBits,
}

/// 串口发送轮询预算。早期启动尚无计时服务，每次等待使用固定的状态寄存器读取次数。
const TX_SPIN_BUDGET: usize = 10_000_000;

/// 有界轮询发送状态。就绪时返回 `true`，耗尽预算时返回 `false`。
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
