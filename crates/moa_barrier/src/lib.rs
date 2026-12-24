//! CPU barriers and processor hints.
//!
//! [`compiler_barrier`] works on all targets. The remaining interfaces support bare-metal `AArch64`
//! kernels and user programs and panic on other targets. The shareability domain and memory
//! attributes must match the object. Concurrent access to shared Rust data still requires atomic
//! operations or locks.

#![no_std]
#![cfg_attr(
    all(target_arch = "aarch64", target_os = "none"),
    feature(stdarch_arm_hints, stdarch_arm_barrier)
)]

use core::sync::atomic::{self, Ordering};

/// Hint to the processor while spinning, without scheduling or blocking the current thread.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn cpu_relax() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            core::arch::aarch64::__yield();
        },
        _ => {
            unreachable!("cpu_relax is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Compiler memory barrier
///
/// Prevent the compiler from moving memory accesses across this barrier.
#[inline(always)]
pub fn compiler_barrier() {
    atomic::compiler_fence(Ordering::SeqCst);
}

/// Inner Shareable domain read barrier.
///
/// On `AArch64`, `dmb ishld` orders earlier reads before subsequent reads and writes in
/// the Inner Shareable domain.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn inner_read_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB only constrains memory ordering, not memory access. ISHLD is a valid
            // shared domain parameter.
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::ISHLD);
            }
        },
        _ => {
            unreachable!("inner_read_barrier is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Order earlier stores before later stores in the Inner Shareable domain (`dmb ishst`).
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn inner_write_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB only constrains memory ordering, not memory access. ISHST is a valid
            // shared domain parameter.
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::ISHST);
            }
        },
        _ => {
            unreachable!("inner_write_barrier is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Inner Shareable domain full barrier.
///
/// `AArch64` uses `dmb ish` to order reads and writes within the Inner Shareable domain.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn inner_full_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB constrains memory ordering, not memory access. ISH is a valid shared
            // domain parameter.
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::ISH);
            }
        },
        _ => {
            unreachable!("inner_full_barrier is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Wait for earlier stores in the Inner Shareable domain to complete (`dsb ishst`).
///
/// Use this before sending an IPI through the GIC to publish shared data. If only store ordering
/// matters, use [`inner_write_barrier`].
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn inner_store_complete() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DSB only waits for memory access completion and does not access memory. ISHST
            // is a valid shared domain parameter.
            unsafe {
                core::arch::aarch64::__dsb(core::arch::aarch64::ISHST);
            }
        },
        _ => {
            unreachable!("inner_store_complete is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Wait for prior explicit memory accesses and cache maintenance to complete system-wide (`dsb sy`)
/// before executing further instructions.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn system_complete() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DSB is executable at EL0 and higher exception levels. SY specifies read-write
            // access across the entire system domain.
            unsafe { core::arch::aarch64::__dsb(core::arch::aarch64::SY) };
        },
        _ => unreachable!("system_complete is only implemented for aarch64 bare-metal targets"),
    }
}

/// Order reads from coherent DMA memory before later reads and writes (`dmb oshld`).
///
/// Read the device's ownership or status bit first. Once the device returns the descriptor, issue
/// the barrier before reading the remaining fields or buffer contents.
///
/// The barrier orders accesses in the Outer Shareable domain. It does not wait for completion.
/// Non-coherent DMA still requires explicit cache maintenance.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn dma_read_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB only constrains memory ordering, not memory access. OSHLD is a valid
            // shared domain parameter.
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::OSHLD);
            }
        },
        _ => {
            unreachable!("dma_read_barrier is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Order stores to coherent DMA memory as observed by the device (`dmb oshst`).
///
/// Fill in the descriptor, issue the barrier, then set the ownership bit to hand it to the device.
/// For a doorbell register, `writel` already calls [`before_mmio_write`]. The caller remains
/// responsible for cache maintenance on non-coherent DMA paths.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn dma_write_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB only constrains memory ordering, not memory access. OSHST is a valid
            // shared domain parameter.
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::OSHST);
            }
        },
        _ => {
            unreachable!("dma_write_barrier is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Order reads and writes to coherent DMA memory in the Outer Shareable domain (`dmb osh`).
///
/// Use this when a device status read must follow a write that hands ownership to the device. The
/// caller must still maintain caches for non-coherent DMA.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn dma_full_barrier() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: DMB only constrains memory ordering, not memory access. OSH is a valid shared
            // domain parameter.
            unsafe {
                core::arch::aarch64::__dmb(core::arch::aarch64::OSH);
            }
        },
        _ => {
            unreachable!("dma_full_barrier is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Order earlier stores, including writes to DMA buffers, before an MMIO write.
///
/// The `writel` accessor calls this wrapper around [`dma_write_barrier`]
/// before writing the register.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn before_mmio_write() {
    dma_write_barrier();
}

/// Order an MMIO read before later reads and writes.
///
/// Pass the register value returned by `readl`. After [`dma_read_barrier`], a branch depends on
/// `value`. A subsequent [`context_sync`] before a timer read must wait for that branch to resolve,
/// keeping the MMIO read latency outside the timed interval.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn after_mmio_read(value: u64) {
    dma_read_barrier();
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: Only performs EOR on registers. Tmp remains 0, so CBNZ will never branch. No
            // memory access, no stack usage, no flag modification. nomem is not declared, and thus
            // behaves like the previous DMB as a compiler barrier, preventing
            // reordering of both operations.
            unsafe {
                core::arch::asm!(
                    "eor {tmp}, {value}, {value}",
                    "cbnz {tmp}, .",
                    value = in(reg) value,
                    tmp = out(reg) _,
                    options(nostack, preserves_flags),
                );
            }
        },
        _ => {
            // The readback value is used solely for constructing `AArch64` control dependencies.
            // Other targets have no corresponding implementation.
            let _ = value;
            unreachable!("after_mmio_read is only implemented for aarch64 bare-metal targets");
        },
    }
}

/// Synchronize the instruction stream with changes to the current context (`isb sy`).
///
/// Subsequent instructions see the updated system registers. Data ordering and cache maintenance
/// require separate operations.
///
/// # Panics
///
/// Panics unless the target is bare-metal `AArch64`.
#[inline(always)]
pub fn context_sync() {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            // SAFETY: ISB refreshes the pipeline only, not memory. SY is the only valid parameter.
            unsafe {
                core::arch::aarch64::__isb(core::arch::aarch64::SY);
            }
        },
        _ => {
            unreachable!("context_sync is only implemented for aarch64 bare-metal targets");
        },
    }
}
