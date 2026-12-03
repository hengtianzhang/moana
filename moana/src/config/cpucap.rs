// SPDX-License-Identifier: Apache-2.0
//! 本核启动时核对的 CPU 能力。

use moa_uapi::HwCap;

use super::{CpuCap, KernelConfig};
use crate::arch::{Ctr, Isar0, Pfr0, asid_bits};

/// 本核启动校验通过后可向 EL0 通告的能力。
pub(crate) const fn user_hwcap(cap: &CpuCap) -> [u64; HwCap::WORDS] {
    let mut hwcap = HwCap::Fp.word_mask() | HwCap::Asimd.word_mask();
    if cap.has_crc32 {
        hwcap |= HwCap::Crc32.word_mask();
    }
    if cap.has_atomics {
        hwcap |= HwCap::Atomics.word_mask();
    }
    [hwcap, 0, 0]
}

#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> bool {
    let pfr0 = Pfr0::read();
    // 用户 ABI 要求基础 FP 和 ASIMD。
    if !pfr0.has_fp || !pfr0.has_asimd || (C::CPU_CAP.has_gicv3 && !pfr0.has_gicv3) {
        return false;
    }

    if C::CPU_CAP.has_crc32 || C::CPU_CAP.has_atomics {
        let isar0 = Isar0::read();
        if (C::CPU_CAP.has_crc32 && !isar0.has_crc32)
            || (C::CPU_CAP.has_atomics && !isar0.has_atomics)
        {
            return false;
        }
    }

    if asid_bits().is_none_or(|bits| C::ASID_BITS > bits) {
        return false;
    }

    let ctr = Ctr::read();
    if C::ICACHE_LINE_BYTES != ctr.iline_bytes
        || C::DCACHE_LINE_BYTES != ctr.dline_bytes
        || C::ICACHE_PIPT != ctr.icache_pipt()
    {
        return false;
    }

    if C::DMA_CACHE_ALIGNMENT != 0
        && (C::DMA_CACHE_ALIGNMENT < ctr.dline_bytes as usize
            || ctr.writeback_granule_bytes.is_some_and(|bytes| C::DMA_CACHE_ALIGNMENT < bytes))
    {
        return false;
    }

    (!C::CPU_CAP.has_cache_idc || ctr.effective_idc())
        && (!C::CPU_CAP.has_cache_dic || ctr.supports_dic())
}

#[cfg(test)]
mod tests {
    use super::{CpuCap, user_hwcap};

    #[test]
    fn user_hwcap_adds_only_enabled_and_supported_extensions_to_the_abi() {
        let base = CpuCap { has_gicv3: true, has_sve: true, ..CpuCap::NONE };
        assert_eq!(user_hwcap(&base), [0x3, 0, 0]);
        assert_eq!(user_hwcap(&CpuCap { has_crc32: true, ..base }), [0x83, 0, 0]);
        assert_eq!(user_hwcap(&CpuCap { has_atomics: true, ..base }), [0x103, 0, 0]);
    }
}
