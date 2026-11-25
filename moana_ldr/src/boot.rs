//! 启动汇编完成初始化后进入的加载器主核代码。

use moa_barrier::cpu_relax;

use crate::cpus::cpus_init_cpu;
use crate::head::enable_exceptions;
use crate::{EarlyIrqchip, EarlySerial, LdrConfig, this_affinity};

/// 加载器主核的 Rust 入口。
///
/// # Safety
/// 须由启动主核在建立 Device 映射、清零 BSS 并准备好板级串口后进入一次。
pub(crate) unsafe extern "Rust" fn primary<C: LdrConfig>() -> ! {
    // SAFETY: 调用方保证启动环境和串口硬件已就绪，初始化期间由主核独占设备。
    unsafe { C::SERIAL.init() };
    enable_exceptions();

    println!("Entering Moana loader ({})", C::BOARDNAME);

    // SAFETY: 启动主核独占控制器，Device 映射有效，本核 IRQ 已重新屏蔽。
    unsafe {
        C::IRQCHIP.init_global();
        C::IRQCHIP.init_cpu(this_affinity());
        C::IRQCHIP.init_spi_routes(C::SPI_ROUTES);
    }

    cpus_init_cpu::<C>();

    loop {
        cpu_relax();
    }
}
