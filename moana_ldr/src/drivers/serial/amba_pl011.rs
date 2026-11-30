//! PL011 和固定波特率 SBSA 串口。

use moa_align::is_aligned;
use moa_boot::PhysRange;
use moa_mmio::{readl, writel};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use super::config::{self, SerialBaudrate};
use super::dispatch::{BASE, Serial};
use crate::drivers::dispatch::{MmioRanges, const_mmio_table};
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

/// 通过 32 位 MMIO 访问的 PL011 或 SBSA 串口配置。
#[derive(Clone, Copy, Debug)]
pub struct Pl011Config {
    phys: PhysAddr,
    divisors: Option<BaudDivisors>,
}

impl Pl011Config {
    /// 以物理 MMIO 基址、输入时钟（Hz）和波特率创建 8N1 PL011。
    ///
    /// # Panics
    /// 波特率为零或分频超出寄存器范围时触发。
    pub const fn new(phys: PhysAddr, clock_hz: u32, baudrate: SerialBaudrate) -> Self {
        let baudrate = baudrate.hz() as u64;
        assert!(baudrate != 0, "PL011 baudrate must be nonzero");
        // 将分频乘以 64 后就近取整，小数进位自然计入整数分频。
        let scaled = (4 * clock_hz as u64 + baudrate / 2) / baudrate;
        let integer = scaled / FRACTION_SCALE;
        assert!(integer != 0 && integer <= u16::MAX as u64, "invalid PL011 clock/baudrate divisor");
        let [low, high, ..] = integer.to_le_bytes();
        let fraction = (scaled % FRACTION_SCALE).to_le_bytes()[0];
        let divisors = BaudDivisors { integer: u16::from_le_bytes([low, high]), fraction };
        Self { phys, divisors: Some(divisors) }
    }

    /// 创建已由平台配置线路和波特率的固定配置 SBSA 串口。
    pub const fn new_sbsa(phys: PhysAddr) -> Self {
        Self { phys, divisors: None }
    }
}

impl const MmioRanges<Self> for Pl011Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        assert!(is_aligned(config.phys.value(), u64::SZ_4), "PL011 base must be 4-byte aligned");
        const_mmio_table(&[&[PhysRange::from(config.phys, u64::SZ_4K)]])
    }
}

impl Serial for Pl011Config {
    /// 屏蔽串口中断，配置 PL011 分频、8N1 和 FIFO。SBSA 模式沿用平台配置。
    ///
    /// # Safety
    /// 须在加载器主核进入 Rust 后调用，基址须按 4 字节对齐。
    /// 加载器的 Device 映射须覆盖该串口用到的寄存器。
    /// 调用方须保证设备已上电、解除复位，时钟及引脚已配置，并独占寄存器访问。
    unsafe fn init(&self) {
        // SAFETY: 调用方保证加载器已完成 Device 映射，所访问寄存器均支持 32 位访问。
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
            // LCRH 写入同时锁存 IBRD 和 FBRD。
            writel(base + UART_LCRH, LCRH_WLEN_8 | LCRH_FEN);
            writel(base + UART_CR, CR_UARTEN | CR_TXE | CR_RXE | CR_RTS);
        }
    }

    /// 原样提交字节。等待 FIFO 空间超时时跳过当前字节，继续处理后续字节。
    ///
    /// # Safety
    /// 须先成功初始化设备。调用期间映射须持续有效，且调用方独占寄存器访问。
    unsafe fn write_bytes(&self, bytes: &[u8]) {
        // SAFETY: 调用方保证初始化已完成且 Device 映射有效，FR 和 DR 支持 32 位访问。
        unsafe {
            let base = BASE.get();
            for &byte in bytes {
                if config::wait_tx_ready(|| readl(base + UART_FR) & FR_TXFF == 0) {
                    writel(base + UART_DR, u32::from(byte));
                }
            }
        }
    }
}
