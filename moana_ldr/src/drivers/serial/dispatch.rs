//! 按板型配置选择早期串口。

use moa_sync::InitOnce;
use moa_uapi::PhysRange;

use super::amba_pl011::Pl011Config;
use super::uart16550::Uart16550Config;
use crate::config::{LoaderConfig, SerialConfig};
use crate::drivers::dispatch::MmioRanges;

pub(super) static BASE: InitOnce<usize> = InitOnce::uninit();

/// 加载器通过板级配置初始化串口并输出启动日志。
pub(super) trait Serial: const MmioRanges<Self> {
    /// 初始化串口寄存器。
    ///
    /// # Safety
    /// 主核须在设备映射、电源、时钟、复位和引脚就绪后独占调用一次。
    /// 配置的基址、寄存器布局和访问宽度须符合硬件要求。
    unsafe fn init(&self);

    /// 将字节写入已初始化的串口。
    ///
    /// # Safety
    /// 初始化结果须对调用核可见，设备映射须有效，调用期间须独占串口。
    unsafe fn write_bytes(&self, bytes: &[u8]);
}

/// 返回板型所选串口的物理寄存器区间。
pub(crate) const fn mmio_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const {
        match &C::SERIAL {
            SerialConfig::Pl011(config) => Pl011Config::mmio_ranges(config),
            SerialConfig::Uart16550(config) => Uart16550Config::mmio_ranges(config),
        }
    }
}

/// 启动主核完成板型初始化后，配置所选串口。
pub(crate) fn init<C: LoaderConfig>() {
    // SAFETY: 唯一调用点在主核的 primary 中，Device 映射和板型 early_init 已完成。
    // 本核 IRQ 仍屏蔽，从核尚未启动，主核独占串口寄存器和 BASE。
    unsafe {
        match &C::SERIAL {
            SerialConfig::Pl011(config) => config.init(),
            SerialConfig::Uart16550(config) => config.init(),
        }
    }
}

/// 向早期串口写入字节。
///
/// # Safety
/// 初始化须已完成并对调用核可见。调用期间设备映射须有效且串口须独占。
pub(crate) unsafe fn write_bytes<C: LoaderConfig>(bytes: &[u8]) {
    // SAFETY: 调用方保证初始化完成、映射有效且持有控制台锁。
    unsafe {
        match &C::SERIAL {
            SerialConfig::Pl011(config) => config.write_bytes(bytes),
            SerialConfig::Uart16550(config) => config.write_bytes(bytes),
        }
    }
}
