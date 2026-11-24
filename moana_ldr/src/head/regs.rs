//! 加载器入口使用的系统寄存器和页表描述符常量。

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        // 启动状态：CurrentEL
        pub(super) const CURRENT_EL_EL2: u64 = 2 << 2;

        // PSTATE：异常屏蔽位与执行模式
        const PSR_F_BIT: u64 = 1 << 6;
        const PSR_I_BIT: u64 = 1 << 7;
        const PSR_A_BIT: u64 = 1 << 8;
        const PSR_D_BIT: u64 = 1 << 9;
        const PSR_MODE_EL1H: u64 = 0b0101;

        /// 从 `EL2` 返回到 `EL1h` 时屏蔽调试异常、`SError`、`IRQ` 和 `FIQ`。
        pub(super) const PSR_EL1H_MASKED: u64 =
            PSR_F_BIT | PSR_I_BIT | PSR_A_BIT | PSR_D_BIT | PSR_MODE_EL1H;

        pub(super) const MDSCR_EL1_TDCC: u64 = 1 << 12;

        pub(super) const ID_AA64DFR0_PMUVER_SHIFT: u64 = 8;
        pub(super) const ID_AA64DFR0_PMUVER_NI: u64 = 0;
        pub(super) const ID_AA64DFR0_PMUVER_IMP_DEF: u64 = 0xf;

        // 启动配置。
        // 历史 RES1 位集合；实现相应架构扩展时，位 11、20、22 分别为 EOS、TSCXT、EIS，
        // 位 28、29 分别为 nTLSMD、LSMAOE，不能无条件视为保留位。
        // 此处均置 1，保持现有启动配置。
        const SCTLR_EL1_RES1: usize = 1 << 11 | 1 << 20 | 1 << 22 | 1 << 28 | 1 << 29;
        const SCTLR_EL2_RES1: usize =
            1 << 4 | 1 << 5 | 1 << 11 | 1 << 16 | 1 << 18 | 1 << 22 | 1 << 23 | 1 << 28 | 1 << 29;

        /// 开 MMU 前的 SCTLR 初始配置；EE / E0E 清零，使用小端。
        pub(super) const SCTLR_EL1_INITIAL: usize = SCTLR_EL1_RES1;
        pub(super) const SCTLR_EL2_INITIAL: usize = SCTLR_EL2_RES1;

        const SCTLR_ELX_M: usize = 1 << 0;
        const SCTLR_ELX_C: usize = 1 << 2;
        const SCTLR_ELX_SA: usize = 1 << 3;
        const SCTLR_ELX_I: usize = 1 << 12;

        /// 开启 `EL1` 的 MMU、数据缓存、指令缓存与栈指针对齐检查。
        pub(super) const SCTLR_EL1_SET: usize =
            SCTLR_EL1_INITIAL | SCTLR_ELX_M | SCTLR_ELX_C | SCTLR_ELX_SA | SCTLR_ELX_I;

        // TCR_EL1：TTBR0 使用 48 位 VA、4 KiB 粒度和内共享 WBWA 页表遍历。
        const TCR_T0SZ: u64 = 64 - 48;
        const TCR_T1SZ_SHIFT: u64 = 16;
        const TCR_CACHE_FLAGS: u64 = (1 << 8) | (1 << 10);
        const TCR_SHARED: u64 = 3 << 12;
        const TCR_EPD1: u64 = 1 << 23;
        // TG0 的 4 KiB 编码为 0，TG1 为 2。EPD1 禁止 TTBR1 页表遍历。
        const TCR_GRANULE_4K: u64 = 2 << 30;
        pub(super) const TCR_IPS_SHIFT: u64 = 32;

        pub(super) const TCR_FLAGS: u64 = TCR_T0SZ
            | (TCR_T0SZ << TCR_T1SZ_SHIFT)
            | TCR_CACHE_FLAGS
            | TCR_SHARED
            | TCR_EPD1
            | TCR_GRANULE_4K;

        pub(super) const ID_AA64MMFR0_PARANGE_SHIFT: u64 = 0;
        pub(super) const ID_AA64MMFR0_TGRAN_SHIFT: u64 = 28;

        /// 将板型物理地址位宽转换为 `TCR_EL1.IPS`，启动页表采用至多 48 位的格式。
        pub(super) const fn pa_range(pa_bits: u8) -> u64 {
            match pa_bits {
                32 => 0,
                36 => 1,
                40 => 2,
                42 => 3,
                44 => 4,
                48 | 52 => 5,
                _ => panic!("unsupported loader physical address width"),
            }
        }

        pub(super) const DESC_TABLE: u64 = 0b11;

        const DESC_BLOCK: u64 = 0b01;
        const DESC_INNER_SHAREABLE: u64 = 0b11 << 8;
        const DESC_AF: u64 = 1 << 10;
        const DESC_PXN: u64 = 1 << 53;
        const DESC_UXN: u64 = 1 << 54;

        const MAIR_DEVICE_NGNRE_INDEX: u64 = 1;
        const MAIR_NORMAL_INDEX: u64 = 4;

        /// `Attr1` 为 `Device-nGnRE`，`Attr4` 为内外层 WBWA 的 Normal 内存。
        pub(super) const MAIR_ATTR: u64 =
            (0x04 << (MAIR_DEVICE_NGNRE_INDEX * 8)) | (0xff << (MAIR_NORMAL_INDEX * 8));

        /// 启动期 Normal 内存块的描述符属性，使用 `MAIR_EL1.Attr4`。
        pub(super) const BOOT_MM_NORMALFLAGS: u64 =
            DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | (MAIR_NORMAL_INDEX << 2);
        /// 启动期 Device 内存块的描述符属性，使用 `MAIR_EL1.Attr1` 的 `Device-nGnRE`。
        pub(super) const BOOT_MM_DEVICEFLAGS: u64 =
            DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | (MAIR_DEVICE_NGNRE_INDEX << 2) |
            DESC_PXN | DESC_UXN;
    }
    _ => {}
}
