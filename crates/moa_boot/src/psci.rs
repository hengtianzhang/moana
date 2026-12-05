// SPDX-License-Identifier: Apache-2.0
//! `PSCI` 固件接口的共享定义。

use moa_types::repr_enum;

/// PSCI 0.2 的版本查询结果。
pub const PSCI_0_2: i32 = 2;

repr_enum! {
    /// PSCI 的必选操作。涉及物理地址的操作使用 64 位调用约定。
    pub enum PsciFunction: u32 {
        /// 查询固件版本。
        Version = 0x8400_0000,
        /// 请求本核挂起。
        Suspend = 0xc400_0001,
        /// 本核下线。
        Off = 0x8400_0002,
        /// 启动目标核。
        On = 0xc400_0003,
        /// 查询目标核逻辑电源状态。
        Affinity = 0xc400_0004,
        /// 关闭整机。
        SystemOff = 0x8400_0008,
        /// 冷复位整机。
        SystemReset = 0x8400_0009,
        /// PSCI 1.0 起必选，用于识别 `CPU_SUSPEND` 的参数格式。
        Features = 0x8400_000a,
    }
}

/// 固件约定的 `PSCI` 调用通道。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PsciConduit {
    /// 通过 `SMC` 调用。
    Smc,
    /// 通过 `HVC` 调用。
    Hvc,
}

impl PsciConduit {
    /// 返回设备树 `method` 属性使用的名称。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Smc => "smc",
            Self::Hvc => "hvc",
        }
    }

    /// 查询并校验固件版本，返回 PSCI 主次版本的原始编码。
    ///
    /// # Errors
    ///
    /// 查询失败或版本低于 0.2 时返回固件的原始结果。
    ///
    /// # Safety
    ///
    /// 调用者须在固件支持的特权态使用平台指定的通道。
    #[inline(always)]
    pub unsafe fn validate_version(self) -> Result<u32, i32> {
        // SAFETY: 调用方已选择有效通道，PSCI_VERSION 无参数。
        let version = unsafe { self.invoke(PsciFunction::Version, 0, 0, 0) };
        let encoded = u32::try_from(version).map_err(|_| version)?;
        if version >= PSCI_0_2 { Ok(encoded) } else { Err(version) }
    }

    /// 通过板型指定的通道执行 PSCI 操作。
    ///
    /// # Safety
    /// 调用者须在相应特权态满足该功能的电源、内存和入口约定。
    #[inline]
    pub unsafe fn invoke(self, function: PsciFunction, a: u64, b: u64, c: u64) -> i32 {
        core::cfg_select! {
            all(target_arch = "aarch64", target_os = "none") => {
                use core::arch::asm;

                let result: i32;
                macro_rules! invoke {
                    ($op:literal) => {
                        unsafe { asm!($op, inlateout("w0") function.value() => result,
                            inlateout("x1") a => _, inlateout("x2") b => _, inlateout("x3") c => _,
                            clobber_abi("C"), options(nostack)) }
                    };
                }
                if matches!(function, PsciFunction::On | PsciFunction::Off | PsciFunction::Suspend) {
                    moa_barrier::system_complete();
                }
                match self {
                    Self::Hvc => invoke!("hvc #0"),
                    Self::Smc => invoke!("smc #0"),
                }
                result
            }
            _ => { let _ = (self, function, a, b, c); unreachable!() }
        }
    }
}
