//! 启动汇编完成本核初始化后进入的加载器 Rust 入口。

use moa_barrier::cpu_relax;

use crate::config::{EarlyIrqchip, EarlySerial, LdrConfig};
use crate::cpus::{bringup, cpus_init_cpu, publish_secondary_online, this_affinity};
use crate::head::enable_exceptions;
use crate::packages::BootPackages;

/// 加载器主核的 Rust 入口。
///
/// # Safety
/// 须由启动主核在建立 Device 映射、清零 BSS 并准备好板级串口后进入一次。
/// 进入时本核 IRQ 须已屏蔽。
/// `cpuid` 须为主核在 `C::CPU_MAP` 中的下标。
pub(crate) unsafe extern "Rust" fn primary<C: LdrConfig>(cpuid: usize) -> ! {
    C::early_init();

    // SAFETY: 调用方保证启动环境和串口硬件已就绪，初始化期间由主核独占设备。
    unsafe { C::SERIAL.init() };
    println!("Entering Moana loader ({})", C::BOARDNAME);

    // SAFETY: 启动主核独占控制器，Device 映射有效，本核 IRQ 仍处于屏蔽状态。
    unsafe {
        C::IRQCHIP.init_global();
    }
    bringup::<C>(cpuid);
    // SAFETY: 主核独占分发器，所有从核的本地初始化结果均已发布。
    unsafe {
        C::IRQCHIP.init_cpu(this_affinity());
        C::IRQCHIP.init_spi_routes(C::SPI_ROUTES);
    }
    enable_exceptions();

    let packages = BootPackages::from_linker();
    if !packages.kernel.is_empty() || !packages.app.is_empty() {
        println!(
            "Boot packages: kernel={} bytes, app={} bytes",
            packages.kernel.len(),
            packages.app.len()
        );
    }

    C::late_init();
    loop {
        cpu_relax();
    }
}

/// 加载器从核的 Rust 入口。
///
/// # Safety
/// 裸机目标上，启动汇编须已安装本核的独占栈和异常向量，并保持 IRQ 屏蔽。
/// 主核的静态数据、Device 映射、串口和中断控制器全局配置须已对本核可见。
/// `cpuid` 须为本核在 `C::CPU_MAP` 中的下标。
pub(crate) unsafe extern "Rust" fn secondary<C: LdrConfig>(cpuid: usize) -> ! {
    assert_eq!(cpus_init_cpu::<C>(), cpuid, "secondary CPU ID does not match its affinity");
    // SAFETY: 主核在 CPU_ON 前已发布全局配置，从核在 IRQ 屏蔽时初始化本地接口。
    unsafe {
        C::IRQCHIP.init_cpu(this_affinity());
    }
    enable_exceptions();
    publish_secondary_online(cpuid);

    C::secondary_init();
    loop {
        cpu_relax();
    }
}
