//! CPU capability catalog and user-space bitmap layout.

use moa_cpucap::{Capability, CpuCap, HwCap};

#[test]
fn hwcap_bits_keep_their_word_positions() {
    for (capability, hwcap, word, mask) in [
        (Capability::Crc32, HwCap::Crc32, 0, 1 << 7),
        (Capability::Fphp, HwCap::Fphp, 0, 1 << 9),
        (Capability::Asimdhp, HwCap::Asimdhp, 0, 1 << 10),
        (Capability::Asimdrdm, HwCap::Asimdrdm, 0, 1 << 12),
        (Capability::Lrcpc, HwCap::Lrcpc, 0, 1 << 15),
        (Capability::Dcpop, HwCap::Dcpop, 0, 1 << 16),
        (Capability::Asimddp, HwCap::Asimddp, 0, 1 << 20),
        (Capability::Dcpodp, HwCap::Dcpodp, 1, 1),
        (Capability::Poe, HwCap::Poe, 1, 1 << 63),
        (Capability::MteFar, HwCap::MteFar, 2, 1),
    ] {
        assert_eq!(capability.hwcap(), Some(hwcap));
        assert_eq!(hwcap.word_index(), word);
        assert_eq!(hwcap.word_mask(), mask);
    }
    assert_eq!(Capability::Gicv3.hwcap(), None);
}

#[test]
fn user_hwcap_exposes_only_baseline_and_enabled_supported_capabilities() {
    let base = CpuCap {
        has_gicv3: true,
        has_sve: true,
        has_dcpodp: true,
        has_mte_far: true,
        ..CpuCap::NONE
    };
    assert_eq!(base.user_hwcap(), [0x3, 0, 0]);
    assert_eq!(CpuCap { has_evtstrm: true, ..base }.user_hwcap(), [0x7, 0, 0]);
    assert_eq!(CpuCap { has_aes: true, ..base }.user_hwcap(), [0xb, 0, 0]);
    assert_eq!(CpuCap { has_pmull: true, ..base }.user_hwcap(), [0x13, 0, 0]);
    assert_eq!(CpuCap { has_sha1: true, ..base }.user_hwcap(), [0x23, 0, 0]);
    assert_eq!(CpuCap { has_sha2: true, ..base }.user_hwcap(), [0x43, 0, 0]);
    assert_eq!(CpuCap { has_crc32: true, ..base }.user_hwcap(), [0x83, 0, 0]);
    assert_eq!(CpuCap { has_atomics: true, ..base }.user_hwcap(), [0x103, 0, 0]);
    assert_eq!(CpuCap { has_fphp: true, ..base }.user_hwcap(), [0x203, 0, 0]);
    assert_eq!(CpuCap { has_asimdhp: true, ..base }.user_hwcap(), [0x403, 0, 0]);
    assert_eq!(CpuCap { has_asimdrdm: true, ..base }.user_hwcap(), [0x1003, 0, 0]);
    assert_eq!(CpuCap { has_lrcpc: true, ..base }.user_hwcap(), [0x8003, 0, 0]);
    assert_eq!(CpuCap { has_dcpop: true, ..base }.user_hwcap(), [0x1_0003, 0, 0]);
    assert_eq!(CpuCap { has_asimddp: true, ..base }.user_hwcap(), [0x0010_0003, 0, 0]);
}
