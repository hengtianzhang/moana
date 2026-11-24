//! CPU 屏障与处理器提示
//!
//! `AArch64` 实现在 `target_os = "none"` 的目标上启用，不限制 ABI，用户态与内核态共用。
//! 接口按同步语义命名，不暴露架构指令；`AArch64` 实现使用的 DMB、DSB、ISB 和 YIELD
//! 均可在 EL0 执行，共享域及内存属性仍须与使用场景匹配。
//! 屏障不替代 Rust 原子操作或锁，不能使普通变量的数据竞争合法化。
//!
//! [`barrier`] 是通用编译器屏障；其余接口目前仅实现 `AArch64` 裸机目标，
//! 在其他目标调用会 panic。

#![no_std]
#![cfg_attr(
    all(target_arch = "aarch64", target_os = "none"),
    feature(stdarch_arm_hints, stdarch_arm_barrier)
)]

#[cfg(all(target_arch = "aarch64", target_os = "none"))]
use core::arch::aarch64;
use core::sync::atomic::{self, Ordering};

/// 自旋等待中的处理器提示，不调用调度器或阻塞当前线程。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn cpu_relax() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: YIELD 只是调度提示，不访问内存，也不改变架构状态。
            unsafe {
                aarch64::__yield();
            }
        }
        _ => {
            unreachable!("cpu_relax is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// 编译器内存屏障
///
/// 阻止编译器将内存读写跨越此屏障重排序。
#[inline(always)]
pub fn barrier() {
    atomic::compiler_fence(Ordering::SeqCst);
}

/// 处理器读内存屏障(rmb)
///
/// `AArch64` 使用 `dmb ishld`，排序 Inner Shareable 域内屏障前的读与屏障后的读、写。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn smp_rmb() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；ISHLD 为合法共享域参数。
            unsafe {
                aarch64::__dmb(aarch64::ISHLD);
            }
        }
        _ => {
            unreachable!("smp_rmb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// 处理器写内存屏障(wmb)
///
/// `AArch64` 使用 `dmb ishst`，排序 Inner Shareable 域内屏障前后的写。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn smp_wmb() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；ISHST 为合法共享域参数。
            unsafe {
                aarch64::__dmb(aarch64::ISHST);
            }
        }
        _ => {
            unreachable!("smp_wmb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// 处理器内存屏障
///
/// `AArch64` 使用 `dmb ish`，排序 Inner Shareable 域内屏障前后的读、写。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn smp_mb() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；ISH 为合法共享域参数。
            unsafe {
                aarch64::__dmb(aarch64::ISH);
            }
        }
        _ => {
            unreachable!("smp_mb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// 多处理器写入完成屏障
///
/// 等待此前的写入对所有处理器完成，再执行后续指令，包括 IPI 发送、TLB 维护等不经内存的
/// 操作。[`smp_wmb`] 只排序写入，不等待完成；需要让非内存副作用观察到此前写入时使用本屏障。
/// `AArch64` 使用 `dsb ishst`。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn smp_store_complete() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DSB 只等待访存完成，不访问内存；ISHST 为合法共享域参数。
            unsafe {
                aarch64::__dsb(aarch64::ISHST);
            }
        }
        _ => {
            unreachable!("smp_store_complete is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// DMA 一致性内存读屏障
///
/// 排序 CPU 对与设备共享的一致性内存的读：屏障前的读先于屏障后的读、写。典型用法是先读
/// 描述符的所有权或状态位，确认设备已交还后，再读描述符其余字段或数据缓冲区。
/// `AArch64` 使用 `dmb oshld`（Outer Shareable 域，覆盖设备所在的观察者）。
///
/// 只排序访问，不等待完成，也不替代非一致性 DMA 的缓存维护。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn dma_rmb() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；OSHLD 为合法共享域参数。
            unsafe {
                aarch64::__dmb(aarch64::OSHLD);
            }
        }
        _ => {
            unreachable!("dma_rmb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// DMA 一致性内存写屏障
///
/// 排序 CPU 对与设备共享的一致性内存的写：屏障前的写先于屏障后的写被设备观察到。典型用法
/// 是先填好描述符内容，再写所有权位把描述符交给设备。`AArch64` 使用 `dmb oshst`。
///
/// 写描述符后通过 `writel` 类访问器敲门铃时无需再加本屏障，带屏障的 MMIO 写已包含
/// 同样的排序（见 [`io_wmb`]）。只排序访问，不等待完成，也不替代缓存维护。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn dma_wmb() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；OSHST 为合法共享域参数。
            unsafe {
                aarch64::__dmb(aarch64::OSHST);
            }
        }
        _ => {
            unreachable!("dma_wmb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// DMA 一致性内存全屏障
///
/// 排序 CPU 对与设备共享的一致性内存的读、写：屏障前的读、写先于屏障后的读、写。用于
/// 写后须读（如交还描述符后读设备更新的状态）等 [`dma_rmb`]、[`dma_wmb`] 都不覆盖的
/// 场景。`AArch64` 使用 `dmb osh`。只排序访问，不等待完成，也不替代缓存维护。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn dma_mb() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；OSH 为合法共享域参数。
            unsafe {
                aarch64::__dmb(aarch64::OSH);
            }
        }
        _ => {
            unreachable!("dma_mb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// MMIO 写前屏障(写设备寄存器之前)
///
/// 即 [`dma_wmb`]：排序此前对普通内存（含 DMA 缓冲区）的写与后续 MMIO 写，配合 `writel`
/// 类访问器使用；不提供 DSB 的完成性保证。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn io_wmb() {
    dma_wmb();
}

/// MMIO 读后屏障(读设备寄存器之后)
///
/// `val` 为刚读回的寄存器值，配合 `readl` 类访问器使用。先发 [`dma_rmb`]，排序此前的
/// MMIO 读与后续读、写；`AArch64` 再由 `val` 构造一个恒不跳转的条件分支，使后续指令控制
/// 依赖于该读的返回数据。DMB 不排序系统寄存器访问，后续读取计时器前的 [`context_sync`]
/// 须等此分支解析后才能完成，从而保证读后延时从 MMIO 读返回之后才开始计时。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn io_rmb(val: u64) {
    dma_rmb();
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: 只对寄存器做 EOR，tmp 恒为 0，CBNZ 永不跳转；不访问内存、不使用栈、
            // 不改标志位。未声明 nomem，与前面的 DMB 一样充当编译器屏障，二者不会被重排。
            unsafe {
                core::arch::asm!(
                    "eor {tmp}, {val}, {val}",
                    "cbnz {tmp}, .",
                    val = in(reg) val,
                    tmp = out(reg) _,
                    options(nostack, preserves_flags),
                );
            }
        }
        _ => {
            // 读回值只用于构造 AArch64 控制依赖，其他目标无对应实现。
            let _ = val;
            unreachable!("io_rmb is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// 执行上下文同步
///
/// 使此前对系统寄存器、指令流等执行上下文的修改对后续指令生效，并丢弃已经预取的指令。
/// 它不替代数据内存屏障，也不执行缓存维护。`AArch64` 使用 `isb sy`。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn context_sync() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: ISB 只刷新流水线，不访问内存；SY 为唯一合法参数。
            unsafe {
                aarch64::__isb(aarch64::SY);
            }
        }
        _ => {
            unreachable!("context_sync is only implemented for aarch64 bare-metal targets");
        }
    }
}
