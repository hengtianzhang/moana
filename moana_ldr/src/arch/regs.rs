//! System registers and page table descriptor constants used by the loader entrypoint.

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use moa_boot::{SCTLR_EL1_SPAN, TCR_EPD1};

        pub(super) const MDSCR_EL1_TDCC: u64 = 1 << 12;

        pub(super) const ID_AA64DFR0_PMUVER_SHIFT: u64 = 8;
        pub(super) const ID_AA64DFR0_PMUVER_NI: u64 = 0;
        pub(super) const ID_AA64DFR0_PMUVER_IMP_DEF: u64 = 0xf;

        // Boot configuration.
        // Historical RES1 bit set. When implementing architecture extensions, bits 11, 20, 22
        // correspond to EOS, TSCXT, and EIS respectively, bits 28 and 29 correspond to nTLSMD and
        // LSMAOE. These bits are not to be unconditionally treated as reserved.
        // All set to 1 here, maintaining the current boot configuration.
        const SCTLR_EL1_RES1: u64 = 1 << 11 | 1 << 20 | 1 << 22 | 1 << 28 | 1 << 29;

        /// Initial SCTLR configuration before MMU enablement, using little-endian and leaving PAN
        /// configuration for the kernel.
        pub(super) const SCTLR_EL1_INITIAL: u64 = SCTLR_EL1_RES1 | SCTLR_EL1_SPAN;

        const SCTLR_ELX_M: u64 = 1 << 0;
        const SCTLR_ELX_C: u64 = 1 << 2;
        const SCTLR_ELX_SA: u64 = 1 << 3;
        const SCTLR_ELX_I: u64 = 1 << 12;

        /// Enable MMU, data cache, instruction cache, and stack pointer alignment checking in EL1.
        pub(super) const SCTLR_EL1_SET: u64 =
            SCTLR_EL1_INITIAL | SCTLR_ELX_M | SCTLR_ELX_C | SCTLR_ELX_SA | SCTLR_ELX_I;

        // TTBR0 and TTBR1 both use 48-bit VA, 4 KiB granularity, and internal sharing of
        // WBWA page table traversal.
        const TCR_T0SZ: u64 = 64 - 48;
        const TCR_T1SZ_SHIFT: u64 = 16;
        const TCR_CACHE_FLAGS: u64 = (1 << 8) | (1 << 10);
        const TCR_SHARED: u64 = 3 << 12;
        const TCR_TTBR1_CACHE_FLAGS: u64 = (1 << 24) | (1 << 26) | (3 << 28);
        // The 4 KiB granule encoding is 0 for TG0 and 2 for TG1.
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
