//! 通过 PSCI 逐个启动从核，并同步各核的初始化状态。

use core::sync::atomic::{AtomicUsize, Ordering};

use moa_barrier::cpu_relax;

use super::{cpus_init_cpu, psci};
use crate::config::LdrConfig;
use crate::head::__secondary_entry;

// 零表示还没有从核上线。非零值是最后上线的从核逻辑编号加一。
static ONLINE: AtomicUsize = AtomicUsize::new(0);

/// 拉起板型配置中的从核，等待它们完成本地中断接口初始化。
///
/// 主核在页表、串口和全局中断控制器就绪后调用一次。
/// `primary` 是主核在 `C::CPU_MAP` 中的下标。
pub(crate) fn bringup<C: LdrConfig>(primary: usize) {
    let entry = __secondary_entry::<C> as *const () as usize;

    println!("Bringing up secondary CPUs ...");
    assert_eq!(cpus_init_cpu::<C>(), primary, "primary CPU ID does not match its affinity");

    let secondaries = C::CPU_MAP.iter().enumerate().filter(|(cpuid, _)| *cpuid != primary);
    for (cpuid, cpu) in secondaries {
        let affinity = cpu.mpidr_affinity;
        // SAFETY: 主核已完成共享初始化，入口使用恒等映射，目标核关闭且有独占栈槽。
        let status = unsafe { psci::cpu_on(C::PSCI_CONDUIT, affinity, entry, cpuid) };
        assert_eq!(status, 0, "PSCI CPU_ON failed for affinity {affinity:#010x}");

        let expected = cpuid + 1;
        let start = counter();
        while ONLINE.load(Ordering::Acquire) != expected {
            assert!(
                counter().wrapping_sub(start) < C::COUNTER_FREQUENCY_HZ
                    || ONLINE.load(Ordering::Acquire) == expected,
                "timed out waiting for CPU affinity {affinity:#010x}"
            );
            cpu_relax();
        }
    }
    println!("CPUS: Total of {} processors activated.", C::CPU_MAP.len());
}

/// 在本地中断接口初始化后发布上线状态，供主核接着配置 SPI 路由。
pub(crate) fn publish_secondary_online(cpuid: usize) {
    ONLINE.store(cpuid + 1, Ordering::Release);
}

fn counter() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let value: u64;
            // SAFETY: 加载器在 EL1 运行，入口和固件允许读取虚拟计数器。
            unsafe {
                core::arch::asm!(
                    "mrs {value}, cntvct_el0",
                    value = out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            value
        }
        _ => unreachable!("the loader counter requires an AArch64 bare-metal softfloat target"),
    }
}
