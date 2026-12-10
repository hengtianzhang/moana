// SPDX-License-Identifier: Apache-2.0
//! 本核虚拟定时器。

use moa_time::Tick;

/// 当前虚拟计数器的读数。
#[inline]
pub(crate) fn counter() -> Tick {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let value: u64;
            // SAFETY: 内核在 EL1 读取本核虚拟计数器。
            unsafe {
                core::arch::asm!(
                    "mrs {}, cntvct_el0",
                    out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            Tick::from(value)
        }
        _ => unreachable!(),
    }
}

/// 最近写入本核比较器的截止点，`Tick::MAX` 表示定时器已关闭。
#[derive(Debug)]
#[repr(transparent)]
pub(crate) struct Timer(Tick);

impl Timer {
    pub(crate) const fn new() -> Self {
        Self(Tick::MAX)
    }

    /// 本核已经装载的截止点。仅在调度状态尚未修改时用它判断预算到期。
    #[inline(always)]
    pub(crate) const fn deadline(&self) -> Tick {
        self.0
    }

    /// 将定时器重置为已关闭状态，用于启动或固件返回后。
    ///
    /// # Safety
    /// 调用方须屏蔽异常并独占本核虚拟定时器。
    pub(super) unsafe fn reset(&mut self) {
        *self = Self::new();
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方独占 CNTV，屏障使关闭操作在继续调度前生效。
                unsafe {
                    core::arch::asm!("msr cntv_ctl_el0, xzr", "isb",
                        options(nostack, preserves_flags));
                }
            }
            _ => unreachable!(),
        }
    }

    /// 安装绝对截止点，传入 `Tick::MAX` 时关闭定时器。
    ///
    /// # Safety
    /// 调用方须屏蔽异常并独占本核虚拟定时器。软件记录须与硬件一致。
    #[inline(always)]
    pub(super) unsafe fn update(&mut self, deadline: Tick) {
        let previous = self.0;
        if previous == deadline {
            return;
        }
        if deadline == Tick::MAX {
            // SAFETY: 调用方独占 CNTV。
            unsafe { self.reset() };
            return;
        }
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 先更新比较值，仅在原先关闭时重新启用定时器。
                unsafe {
                    core::arch::asm!(
                        "msr cntv_cval_el0, {deadline}",
                        deadline = in(reg) deadline.value(),
                        options(nostack, preserves_flags),
                    );
                    if previous == Tick::MAX {
                        core::arch::asm!(
                            "msr cntv_ctl_el0, {enable}",
                            enable = in(reg) 1u64,
                            options(nostack, preserves_flags),
                        );
                    }
                    core::arch::asm!("isb", options(nostack, preserves_flags));
                }
                self.0 = deadline;
            }
            _ => unreachable!(),
        }
    }
}
