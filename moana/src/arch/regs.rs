// SPDX-License-Identifier: Apache-2.0
//! 内核入口和异常向量使用的 `AArch64` 系统寄存器字段。

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        /// 置位后禁止通过 `TTBR0_EL1` 遍历页表。
        pub(super) const TCR_EPD0: u64 = 1 << 7;

        /// `ESR_EL1.EC` 位于第 31 至 26 位。
        pub(super) const ESR_EC_SHIFT: u32 = 26;
        /// 来自较低异常级的数据中止。
        pub(super) const ESR_EC_LEL_DABT: u32 = 0x24;
        /// 来自较低异常级的指令中止。
        pub(super) const ESR_EC_LEL_IABT: u32 = 0x20;
        /// 来自较低异常级的 `AArch64` SVC。
        pub(super) const ESR_EC_LEL_SVC64: u32 = 0x15;
    }
    _ => {}
}
