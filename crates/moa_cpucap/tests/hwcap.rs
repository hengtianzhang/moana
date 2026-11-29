//! 用户态能力通告的目录和位图布局。

use moa_cpucap::{Capability, HwCap};

#[test]
fn hwcap_bits_keep_their_word_positions() {
    for (capability, hwcap, word, mask) in [
        (Capability::Crc32, HwCap::Crc32, 0, 1 << 7),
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
