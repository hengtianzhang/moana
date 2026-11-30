//! 16550 兼容的 MMIO 串口。

use moa_align::is_aligned;
use moa_boot::PhysRange;
use moa_mmio::{readb, readl, readw, writeb, writel, writew};
use moa_uapi::PhysAddr;

use super::config::{self, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits};
use super::dispatch::{BASE, Serial};
use crate::drivers::dispatch::{MmioRanges, const_mmio_table};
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

/// 16550 寄存器的总线访问宽度，寄存器值位于低 8 位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uart16550IoWidth {
    /// 8 位访问。
    Byte,
    /// 16 位访问。
    HalfWord,
    /// 32 位访问。
    Word,
}

/// 16550 寄存器布局，对应设备树的 `reg-offset`、`reg-shift` 和 `reg-io-width`。
#[derive(Clone, Copy, Debug)]
pub struct Uart16550Registers {
    /// 第一个寄存器相对 MMIO 窗口起点的字节偏移。
    pub offset: usize,
    /// 寄存器索引转换为字节偏移时的左移位数。
    pub shift: u32,
    /// 读写每个寄存器时使用的总线访问宽度。
    pub width: Uart16550IoWidth,
}

/// 可编程的 16550 兼容串口配置。
#[derive(Clone, Copy, Debug)]
pub struct Uart16550Config {
    phys: PhysAddr,
    shift: u32,
    width: Uart16550IoWidth,
    divisor: u16,
    lcr: u8,
}

impl Uart16550Config {
    /// 以物理 MMIO 基址、寄存器布局、输入时钟、波特率和线路格式创建串口。
    ///
    /// # Panics
    /// 首个寄存器地址溢出、波特率为零、分频超出范围或线路格式不受支持时触发。
    pub const fn new(
        phys: PhysAddr,
        registers: Uart16550Registers,
        config: SerialLineConfig,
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
        // SAFETY: 调用方保证此地址处的寄存器支持所选访问宽度。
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
        // SAFETY: 调用方保证此地址处的寄存器支持所选访问宽度。
        unsafe {
            match self.width {
                Uart16550IoWidth::Byte => writeb(addr, value),
                Uart16550IoWidth::HalfWord => writew(addr, u16::from(value)),
                Uart16550IoWidth::Word => writel(addr, u32::from(value)),
            }
        }
    }
}

impl const MmioRanges<Self> for Uart16550Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        // 窗口从首个寄存器延伸到暂存寄存器 SCR 的最后一个总线字节。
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
    /// 屏蔽串口中断，配置分频、线路和 FIFO。
    ///
    /// # Safety
    /// 须在加载器主核进入 Rust 后调用。Device 映射须覆盖所用寄存器，
    /// 寄存器布局和访问宽度须符合硬件。调用方须独占设备，并保证时钟及引脚已就绪，
    /// 设备已上电、解除复位，且可写入线路控制寄存器。
    unsafe fn init(&self) {
        // SAFETY: 调用方保证设备映射、寄存器布局和访问宽度均有效。
        unsafe {
            let base = phys_to_device_virt(self.phys);
            BASE.set(base);

            // 先清 DLAB，确保写入的是 IER。
            let lcr = self.read_reg(base, UART_LCR);
            self.write_reg(base, UART_LCR, lcr & !LCR_DLAB);
            self.write_reg(base, UART_IER, 0);

            // 置 DLAB 后，THR 和 IER 两个偏移分别访问分频低字节和高字节。
            self.write_reg(base, UART_LCR, LCR_DLAB);
            let [low, high] = self.divisor.to_le_bytes();
            self.write_reg(base, UART_THR, low);
            self.write_reg(base, UART_IER, high);
            // 写入线路格式并清 DLAB，再使能和复位 FIFO。
            self.write_reg(base, UART_LCR, self.lcr);
            self.write_reg(
                base,
                UART_FCR,
                FCR_ENABLE | FCR_RX_RESET | FCR_TX_RESET | FCR_TRIGGER_14,
            );
        }
    }

    /// 原样提交字节。等待发送寄存器就绪超时时跳过当前字节，继续处理后续字节。
    ///
    /// # Safety
    /// 须先成功初始化设备。调用期间映射须持续有效，且调用方独占寄存器访问。
    unsafe fn write_bytes(&self, bytes: &[u8]) {
        // SAFETY: 调用方持有有效设备映射，成功初始化后基址有效且 DLAB 已清零。
        unsafe {
            let base = BASE.get();
            for &byte in bytes {
                if config::wait_tx_ready(|| self.read_reg(base, UART_LSR) & LSR_THRE != 0) {
                    self.write_reg(base, UART_THR, byte);
                }
            }
        }
    }
}

const fn line_control(config: SerialLineConfig) -> u8 {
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

const fn divisor(config: SerialLineConfig) -> u16 {
    let baudrate = config.baudrate.hz() as u64;
    assert!(baudrate != 0, "16550 baudrate must be nonzero");
    let divisor = (config.clock_hz as u64) / (16 * baudrate);
    assert!(divisor != 0 && divisor <= u16::MAX as u64, "invalid 16550 clock/baudrate divisor");
    let [low, high, ..] = divisor.to_le_bytes();
    u16::from_le_bytes([low, high])
}

#[cfg(test)]
mod tests {
    use moa_uapi::PhysAddr;

    use super::{Uart16550Config, Uart16550IoWidth, Uart16550Registers};
    use crate::drivers::dispatch::MmioRanges;
    use crate::drivers::serial::{
        SerialBaudrate, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits,
    };

    const fn window(shift: u32, width: Uart16550IoWidth) -> (u64, u64) {
        let line = SerialLineConfig {
            clock_hz: 24_000_000,
            baudrate: SerialBaudrate::B115200,
            data_bits: SerialDataBits::Eight,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
        };
        let registers = Uart16550Registers { offset: 0x1000, shift, width };
        let uart = Uart16550Config::new(PhysAddr::from(0x1000), registers, line);
        let [range] = Uart16550Config::mmio_ranges(&uart) else {
            panic!("expected one UART register window");
        };
        (range.start.value(), range.end.value())
    }

    #[test]
    fn register_window_includes_offset_stride_and_last_access_width() {
        assert_eq!(const { window(0, Uart16550IoWidth::Byte) }, (0x2000, 0x2008));
        assert_eq!(const { window(2, Uart16550IoWidth::HalfWord) }, (0x2000, 0x201e));
        assert_eq!(const { window(2, Uart16550IoWidth::Word) }, (0x2000, 0x2020));
    }
}
