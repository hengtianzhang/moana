//! 按板型配置选择早期串口。

use moa_boot::PhysRange;
use moa_sync::InitOnce;

use super::amba_pl011::Pl011Config;
use crate::config::{EarlySerialConfig, LoaderConfig};

pub(super) static BASE: InitOnce<usize> = InitOnce::uninit();

/// 返回板型所选串口的物理寄存器区间。
pub(crate) const fn mmio_range(config: EarlySerialConfig) -> PhysRange {
    match config {
        EarlySerialConfig::Pl011(config) => config.mmio_range(),
        EarlySerialConfig::Uart16550(config) => config.mmio_range(),
    }
}

/// 在启动主核初始化串口。
///
/// # Safety
/// Device 映射、电源、复位、时钟和引脚须已就绪，调用期间须独占设备。
pub(crate) unsafe fn init<C: LoaderConfig>() {
    // SAFETY: 调用方保证串口可访问且由主核独占。
    unsafe {
        match C::SERIAL {
            EarlySerialConfig::Pl011(config) => config.init(),
            EarlySerialConfig::Uart16550(config) => config.init(),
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
        match C::SERIAL {
            EarlySerialConfig::Pl011(_) => Pl011Config::write_bytes(bytes),
            EarlySerialConfig::Uart16550(config) => config.write_bytes(bytes),
        }
    }
}
