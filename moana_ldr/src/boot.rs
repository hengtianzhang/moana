//! 启动汇编完成本核初始化后进入的加载器 Rust 入口。

use core::mem::offset_of;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use moa_barrier::{cpu_relax, inner_store_complete};
use moa_boot::{BootInfo, KernelBootStatus, PAGE_SIZE};
use moa_uapi::{PhysAddr, PhysRange};

use crate::arch::{enable_exceptions, enter_kernel, loader_range};
use crate::config::LoaderConfig;
use crate::cpus::{bringup, cpus_init_cpu, psci_init, publish_secondary_online, this_affinity};
use crate::drivers::{irqchip, serial};
use crate::mmap::phys_ranges;
use crate::packages::{BootPackages, KernelLaunch};
use crate::tick::{tick, tick_init};

const KERNEL_BOOT_TIMEOUT_SECS: u64 = 5;

// 主核逐核发布。收到上一核 ACK 之后，才重用同一个交接槽。
static TARGET: AtomicUsize = AtomicUsize::new(0);

struct LaunchSlot {
    entry: AtomicU64,
    bootinfo: AtomicU64,
    bootinfo_phys: AtomicU64,
    pgd: AtomicU64,
}

static LAUNCH: LaunchSlot = LaunchSlot {
    entry: AtomicU64::new(0),
    bootinfo: AtomicU64::new(0),
    bootinfo_phys: AtomicU64::new(0),
    pgd: AtomicU64::new(0),
};

/// 加载器主核的 Rust 入口。
///
/// # Safety
/// 须由启动主核在建立 Device 映射、清零 BSS 并准备好板级串口后进入一次。
/// 进入时本核 IRQ 须已屏蔽。
/// `cpuid` 须为主核在 `C::CPU_MAP` 中的下标。
/// `allocated_end` 为早期建表消耗的物理页的末端。
pub(crate) unsafe extern "Rust" fn primary<C: LoaderConfig>(cpuid: usize, allocated_end: u64) -> ! {
    C::early_init();

    serial::init::<C>();
    println!("Entering Moana loader ({})", C::BOARDNAME);
    tick_init::<C>();
    psci_init::<C>();

    // SAFETY: 启动主核独占控制器，Device 映射有效，本核 IRQ 仍处于屏蔽状态。
    let irq_count = unsafe { irqchip::init_global::<C>() };
    bringup::<C>(cpuid);
    // SAFETY: 主核独占分发器，所有从核的本地初始化结果均已发布。
    let local_base = unsafe {
        let local_base = irqchip::init_cpu::<C>(this_affinity());
        irqchip::init_spi_routes::<C>();
        local_base
    };
    enable_exceptions();

    println!("Shared memory layout:");
    phys_ranges("Shared RAM", C::SHARED_RAM);

    let packages = BootPackages::from_linker();
    assert!(!packages.kernel.is_empty(), "missing embedded kernel.pkg");
    println!(
        "Boot packages: kernel.pkg={} bytes, app.pkg={} bytes",
        packages.kernel.len(),
        packages.app.len(),
    );

    let loader = loader_range();
    let tables = PhysRange::new(C::LOADER_ALLOC_RAM.start.value().max(PAGE_SIZE), allocated_end);
    // SAFETY: 主核独占应用包和本核尾表的目标范围，并在全部从核之后交接。
    let packages = unsafe { packages.prepare::<C>(cpuid, &loader, &tables) };

    let boot_timeout = const { C::COUNTER_FREQUENCY_HZ as u64 * KERNEL_BOOT_TIMEOUT_SECS };
    for secondary in (0..C::CPU_MAP.len()).filter(|&secondary| secondary != cpuid) {
        // SAFETY: 目标从核仍在加载器等待，装载布局已在任何放行前校验。
        let launch = unsafe { packages.load_cpu::<C>(secondary, irq_count) };
        inner_store_complete();
        LAUNCH.entry.store(launch.entry, Ordering::Relaxed);
        LAUNCH.bootinfo.store(launch.bootinfo, Ordering::Relaxed);
        LAUNCH.bootinfo_phys.store(launch.bootinfo_phys.value(), Ordering::Relaxed);
        LAUNCH.pgd.store(launch.pgd.value(), Ordering::Relaxed);
        print!("Releasing CPU{secondary} to kernel ...");
        let start = tick();
        TARGET.store(secondary + 1, Ordering::Release);

        let status = (launch.bootinfo_phys.value() + offset_of!(BootInfo, kernel_status) as u64)
            as *const AtomicU32;
        // SAFETY: 目标 BootInfo 已初始化，内核保持该页有效，双方只原子访问状态字段。
        let status = unsafe { &*status };
        loop {
            let expired = tick().wrapping_sub(start) >= boot_timeout;
            match KernelBootStatus::from(status.load(Ordering::Acquire)) {
                KernelBootStatus::PENDING => {
                    assert!(!expired, "timed out waiting for CPU{secondary} kernel boot status");
                },
                KernelBootStatus::ACK => {
                    println!(" {} received", KernelBootStatus::ACK);
                    break;
                },
                failure => panic!("CPU{secondary} kernel boot failed: {failure}"),
            }
            cpu_relax();
        }
    }

    // SAFETY: 全部从核均已脱离加载器，主核的装载布局已经校验。
    let launch = unsafe { packages.load_cpu::<C>(cpuid, irq_count) };

    C::late_init();
    println!("Jumping to kernel on boot CPU{cpuid}");
    // SAFETY: 本核的内核映像、入口页表和 BootInfo 已装载完成。
    unsafe { enter_kernel(&launch, local_base) }
}

/// 加载器从核的 Rust 入口。
///
/// # Safety
/// 裸机目标上，启动汇编须已安装本核的独占栈和异常向量，并保持 IRQ 屏蔽。
/// 主核的静态数据、Device 映射、串口和中断控制器全局配置须已对本核可见。
/// `cpuid` 须为本核在 `C::CPU_MAP` 中的下标。
pub(crate) unsafe extern "Rust" fn secondary<C: LoaderConfig>(cpuid: usize) -> ! {
    assert_eq!(cpus_init_cpu::<C>(), cpuid, "secondary CPU ID does not match its affinity");
    // SAFETY: 主核在 CPU_ON 前已发布全局配置，从核在 IRQ 屏蔽时初始化本地接口。
    let local_base = unsafe { irqchip::init_cpu::<C>(this_affinity()) };
    enable_exceptions();
    publish_secondary_online(cpuid);

    while TARGET.load(Ordering::Acquire) != cpuid + 1 {
        cpu_relax();
    }
    C::secondary_init();

    let launch = KernelLaunch {
        entry: LAUNCH.entry.load(Ordering::Relaxed),
        bootinfo: LAUNCH.bootinfo.load(Ordering::Relaxed),
        bootinfo_phys: PhysAddr::from(LAUNCH.bootinfo_phys.load(Ordering::Relaxed)),
        pgd: PhysAddr::from(LAUNCH.pgd.load(Ordering::Relaxed)),
    };
    // SAFETY: Acquire 保证启动信息可见，本核独占其中的中断控制器地址字段。
    unsafe { enter_kernel(&launch, local_base) }
}
