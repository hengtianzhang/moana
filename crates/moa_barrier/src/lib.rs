//! CPU 屏障与处理器提示。
//!
//! [`compiler_barrier`] 可在所有目标使用。其余接口用于 `AArch64` 裸机内核和用户态，
//! 在其他目标调用会 panic。共享域和内存属性须与访问对象匹配。
//! 共享 Rust 数据的并发访问仍须使用原子操作或锁。

#![no_std]
#![cfg_attr(
    all(target_arch = "aarch64", target_os = "none"),
    feature(stdarch_arm_hints, stdarch_arm_barrier)
)]

use core::sync::atomic::{self, Ordering};

/// 供手写 `AArch64` 汇编使用，紧跟间接跳转或返回，阻断顺序推测执行。
#[macro_export]
macro_rules! sls_barrier_asm {
    () => {
        ::core::cfg_select! {
            all(target_arch = "aarch64", target_os = "none", moa_harden_sls) => { "dsb sy\nisb" }
            _ => { "" }
        }
    };
}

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
                core::arch::aarch64::__yield();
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
pub fn compiler_barrier() {
    atomic::compiler_fence(Ordering::SeqCst);
}

/// Inner Shareable 域读屏障。
///
/// `AArch64` 使用 `dmb ishld`，排序 Inner Shareable 域内屏障前的读与屏障后的读、写。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn inner_read_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；ISHLD 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::ISHLD);
            }
        }
        _ => {
            unreachable!("inner_read_barrier is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// Inner Shareable 域写屏障。
///
/// `AArch64` 使用 `dmb ishst`，排序 Inner Shareable 域内屏障前后的写。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn inner_write_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；ISHST 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::ISHST);
            }
        }
        _ => {
            unreachable!("inner_write_barrier is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// Inner Shareable 域全屏障。
///
/// `AArch64` 使用 `dmb ish`，排序 Inner Shareable 域内屏障前后的读、写。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn inner_full_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；ISH 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::ISH);
            }
        }
        _ => {
            unreachable!("inner_full_barrier is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// Inner Shareable 域写入完成屏障。
///
/// 等待本核此前的写入在 Inner Shareable 域内完成，再执行后续指令。
/// 例如，先发布共享数据，再通过 GIC 发送 IPI。仅需排序写入时可使用 [`inner_write_barrier`]。
/// `AArch64` 使用 `dsb ishst`。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn inner_store_complete() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DSB 只等待访存完成，不访问内存；ISHST 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dsb(core::arch::aarch64::ISHST);
            }
        }
        _ => {
            unreachable!("inner_store_complete is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// 全系统完成屏障。
///
/// 等待本核此前的显式内存访问和缓存维护在全系统共享域内完成，再执行后续指令。
/// `AArch64` 使用 `dsb sy`。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn system_complete() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DSB 在 EL0 及更高异常级可执行，SY 指定全系统域内的读写。
            unsafe { core::arch::aarch64::__dsb(core::arch::aarch64::SY) };
        }
        _ => unreachable!("system_complete is only implemented for aarch64 bare-metal targets"),
    }
}

/// DMA 一致性内存读屏障
///
/// 对 CPU 读取设备共享的一致性内存进行排序。屏障前的读先于屏障后的读、写。
/// 典型用法是先读描述符的所有权或状态位，确认设备已交还后，
/// 再读描述符其余字段或数据缓冲区。
/// `AArch64` 使用 `dmb oshld`（Outer Shareable 域，覆盖设备所在的观察者）。
///
/// 只排序访问，不等待完成，也不替代非一致性 DMA 的缓存维护。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn dma_read_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；OSHLD 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::OSHLD);
            }
        }
        _ => {
            unreachable!("dma_read_barrier is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// DMA 一致性内存写屏障
///
/// 对 CPU 写入设备共享的一致性内存进行排序。设备先观察到屏障前的写，再观察到屏障后的写。
/// 典型用法是先填好描述符内容，再写所有权位把描述符交给设备。
/// `AArch64` 使用 `dmb oshst`。
///
/// 通过 `writel` 类访问器写门铃时，访问器已调用 [`before_mmio_write`] 完成所需排序。
/// 非一致性 DMA 的缓存维护由调用者负责。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn dma_write_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；OSHST 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::OSHST);
            }
        }
        _ => {
            unreachable!("dma_write_barrier is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// DMA 一致性内存全屏障
///
/// 排序 CPU 对与设备共享的一致性内存的读、写。
/// 例如，交还描述符后再读取设备更新的状态时，需要写后读排序。
/// `AArch64` 使用 `dmb osh`。非一致性 DMA 的缓存维护由调用者负责。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn dma_full_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB 只约束访存顺序，不访问内存；OSH 为合法共享域参数。
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::OSH);
            }
        }
        _ => {
            unreachable!("dma_full_barrier is only implemented for aarch64 bare-metal targets");
        }
    }
}

/// MMIO 写前屏障(写设备寄存器之前)
///
/// 在 `writel` 类访问器写设备寄存器前调用 [`dma_write_barrier`]，
/// 使此前对普通内存（含 DMA 缓冲区）的写排在该 MMIO 写之前。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn before_mmio_write() {
    dma_write_barrier();
}

/// MMIO 读后屏障(读设备寄存器之后)
///
/// `value` 为 `readl` 类访问器刚读回的寄存器值。
/// [`dma_read_barrier`] 使该 MMIO 读排在后续读写之前。
/// `AArch64` 再用 `value` 构造控制依赖，计时器读取前的 [`context_sync`] 须等分支解析，
/// 从而保证读后延时从 MMIO 读返回后才开始计时。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时 panic。
#[inline(always)]
pub fn after_mmio_read(value: u64) {
    dma_read_barrier();
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: 只对寄存器做 EOR，tmp 恒为 0，CBNZ 永不跳转；不访问内存、不使用栈、
            // 不改标志位。未声明 nomem，与前面的 DMB 一样充当编译器屏障，二者不会被重排。
            unsafe {
                core::arch::asm!(
                    "eor {tmp}, {value}, {value}",
                    "cbnz {tmp}, .",
                    value = in(reg) value,
                    tmp = out(reg) _,
                    options(nostack, preserves_flags),
                );
            }
        }
        _ => {
            // 读回值只用于构造 AArch64 控制依赖，其他目标无对应实现。
            let _ = value;
            unreachable!("after_mmio_read is only implemented for aarch64 bare-metal targets");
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
                core::arch::aarch64::__isb(core::arch::aarch64::SY);
            }
        }
        _ => {
            unreachable!("context_sync is only implemented for aarch64 bare-metal targets");
        }
    }
}
