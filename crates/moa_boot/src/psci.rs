// SPDX-License-Identifier: Apache-2.0
//! `PSCI` 固件接口的共享定义。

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
}
