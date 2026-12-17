//! 加载器入口使用的系统寄存器和页表描述符常量。

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use moa_boot::{SCTLR_EL1_SPAN, TCR_EPD1};

        pub(super) const MDSCR_EL1_TDCC: u64 = 1 << 12;

        pub(super) const ID_AA64DFR0_PMUVER_SHIFT: u64 = 8;
        pub(super) const ID_AA64DFR0_PMUVER_NI: u64 = 0;
        pub(super) const ID_AA64DFR0_PMUVER_IMP_DEF: u64 = 0xf;

        // 启动配置。
        // 历史 RES1 位集合；实现相应架构扩展时，位 11、20、22 分别为 EOS、TSCXT、EIS，
        // 位 28、29 分别为 nTLSMD、LSMAOE，不能无条件视为保留位。
        // 此处均置 1，保持现有启动配置。
        const SCTLR_EL1_RES1: u64 = 1 << 11 | 1 << 20 | 1 << 22 | 1 << 28 | 1 << 29;

        /// 开 MMU 前的 SCTLR 初始配置，使用小端并将 PAN 的配置留给内核。
        pub(super) const SCTLR_EL1_INITIAL: u64 = SCTLR_EL1_RES1 | SCTLR_EL1_SPAN;

        const SCTLR_ELX_M: u64 = 1 << 0;
        const SCTLR_ELX_C: u64 = 1 << 2;
        const SCTLR_ELX_SA: u64 = 1 << 3;
        const SCTLR_ELX_I: u64 = 1 << 12;

        /// 开启 `EL1` 的 MMU、数据缓存、指令缓存与栈指针对齐检查。
        pub(super) const SCTLR_EL1_SET: u64 =
            SCTLR_EL1_INITIAL | SCTLR_ELX_M | SCTLR_ELX_C | SCTLR_ELX_SA | SCTLR_ELX_I;

        // TTBR0 和 TTBR1 均使用 48 位 VA、4 KiB 粒度和内共享 WBWA 页表遍历。
        const TCR_T0SZ: u64 = 64 - 48;
        const TCR_T1SZ_SHIFT: u64 = 16;
        const TCR_CACHE_FLAGS: u64 = (1 << 8) | (1 << 10);
        const TCR_SHARED: u64 = 3 << 12;
        const TCR_TTBR1_CACHE_FLAGS: u64 = (1 << 24) | (1 << 26) | (3 << 28);
        // TG0 的 4 KiB 编码为 0，TG1 为 2。
        const TCR_GRANULE_4K: u64 = 2 << 30;
        pub(super) const TCR_IPS_SHIFT: u64 = 32;

        pub(super) const TCR_FLAGS: u64 = TCR_T0SZ
            | (TCR_T0SZ << TCR_T1SZ_SHIFT)
            | TCR_CACHE_FLAGS
            | TCR_SHARED
            | TCR_EPD1
            | TCR_TTBR1_CACHE_FLAGS
            | TCR_GRANULE_4K;

        pub(super) const ID_AA64MMFR0_PARANGE_SHIFT: u64 = 0;
        pub(super) const ID_AA64MMFR0_TGRAN_SHIFT: u64 = 28;
    },
    _ => {},
}
