//! `moa_rand` 公开接口测试：输出流参考向量、种子混合、各整数类型取数与区间采样。
//!
//! 参考值由独立的 `ChaCha20` 实现（Python `cryptography`）计算，
//! 按本 crate 文档描述的分组、换钥与混合规则得到。

// 构造种子时按位截断是测试目的。
#![allow(clippy::cast_possible_truncation)]

use std::collections::HashSet;

use moa_rand::Rng;

/// 跨越拒绝采样阈值一半的界：约一半的原始输出会被拒绝。
const HALF_REJECT_BOUND: u64 = (1 << 63) + 1;

/// 字节 0..32 组成的种子。
const COUNTING_SEED: [u8; 32] = {
    let mut seed = [0; 32];
    let mut i = 0;
    while i < 32 {
        seed[i] = i as u8;
        i += 1;
    }
    seed
};

#[test]
fn zero_seed_matches_reference() {
    // 首个分组即 RFC 8439 附录 A.1 向量 1：前 32 字节换钥，后 32 字节输出。
    let expected = [
        0x8d48_5751_7c59_41da,
        0x374a_d8b8_3fe0_2477,
        0x1ca1_1815_f4b8_436a,
        0x8665_eeb2_69b6_87c3,
        0xdb3c_b945_28ad_bdaf,
        0x2a16_fed2_6364_feb2,
    ];
    let mut rng = Rng::new([0; 32]);
    for value in expected {
        assert_eq!(rng.random::<u64>(), value);
    }
}

#[test]
fn counting_seed_matches_reference() {
    let expected = [
        0xab23_60a2_e7cc_232b,
        0x647f_c83a_69ef_0e3f,
        0x2da3_f7b1_ea35_8225,
        0x0c41_5b48_a062_27c2,
        0x8e1a_e490_9ca5_412d,
    ];
    let mut rng = Rng::new(COUNTING_SEED);
    for value in expected {
        assert_eq!(rng.random::<u64>(), value);
    }
}

#[test]
fn types_take_exact_width_from_stream() {
    let mut rng = Rng::new(COUNTING_SEED);
    let mut bytes = [0; 4];
    rng.fill(&mut bytes);
    assert_eq!(bytes, [0x2b, 0x23, 0xcc, 0xe7]);
    assert_eq!(rng.random::<u16>(), 0x60a2);
    assert_eq!(rng.random::<u32>(), 0x0e3f_ab23);

    let mut a = Rng::new(COUNTING_SEED);
    let mut b = Rng::new(COUNTING_SEED);
    let mut c = Rng::new(COUNTING_SEED);
    for _ in 0..40 {
        let wide = a.random::<u64>();
        assert_eq!(b.random::<usize>() as u64, wide);
        let low = u32::from(c.random::<u8>()) | u32::from(c.random::<u8>()) << 8;
        let high = u32::from(c.random::<u16>()) | u32::from(c.random::<u8>()) << 16;
        let rest = c.random::<u8>();
        let rebuilt = u64::from(low)
            | u64::from(high) << 16
            | u64::from(rest) << 40
            | u64::from(c.random::<u16>()) << 48;
        assert_eq!(rebuilt, wide);
    }
}

#[test]
fn fill_spans_blocks_consistently() {
    // 跨越多个分组的大块填充与逐字节取数得到相同的流。
    let mut bulk = [0; 200];
    Rng::new(COUNTING_SEED).fill(&mut bulk);
    let mut rng = Rng::new(COUNTING_SEED);
    for &expected in &bulk {
        assert_eq!(rng.random::<u8>(), expected);
    }
    let mut empty = [0; 0];
    rng.fill(&mut empty);
}

#[test]
fn seed_bytes_match_reference() {
    const SEEDED: Rng = Rng::from_seed_bytes(b"moana entropy");
    let mut rng = SEEDED;
    for value in [0x784e_81ec_efd8_066e, 0xa0cd_e269_08e0_bb35, 0x86bf_8e7e_69d8_d5de] {
        assert_eq!(rng.random::<u64>(), value);
    }
}

#[test]
fn mix_discards_buffer_and_matches_reference() {
    let mut rng = Rng::new(COUNTING_SEED);
    let _ = rng.random::<u64>();
    rng.mix(&[0xa5; 40]);
    for value in [0x8010_49ef_71f8_603b, 0xa28b_8077_cb13_bb09, 0x50e1_d60e_9623_8b06] {
        assert_eq!(rng.random::<u64>(), value);
    }
}

#[test]
fn seed_bytes_distinguish_length() {
    // 尾部零字节、空输入与补零组不能混淆。
    let firsts: Vec<u64> = [&[][..], &[0], &[0; 31], &[0; 32], &[0; 33]]
        .iter()
        .map(|bytes| Rng::from_seed_bytes(bytes).random())
        .collect();
    let unique: HashSet<u64> = firsts.iter().copied().collect();
    assert_eq!(unique.len(), firsts.len());
}

#[test]
fn seed_bytes_use_every_byte() {
    let reference = Rng::from_seed_bytes(&[0; 64]).random::<u64>();
    for index in [0, 7, 31, 32, 63] {
        let mut bytes = [0; 64];
        bytes[index] = 1;
        assert_ne!(Rng::from_seed_bytes(&bytes).random::<u64>(), reference);
    }
}

#[test]
fn mix_changes_state_even_for_known_input() {
    let mut mixed = Rng::new(COUNTING_SEED);
    mixed.mix(&[]);
    assert_ne!(mixed.random::<u64>(), Rng::new(COUNTING_SEED).random::<u64>());
}

#[test]
fn debug_hides_state() {
    assert_eq!(format!("{:?}", Rng::new(COUNTING_SEED)), "Rng { .. }");
}

#[test]
fn below_matches_reference() {
    // 首组前 16 次原始采样中有 8 次被拒绝，覆盖重采样路径。
    let expected_u64 = [
        0x323f_e41d_34f7_871f,
        0x16d1_fbd8_f51a_c112,
        0x4c83_230e_5566_26bd,
        0x217d_2bd5_b43b_a1e1,
        0x5aa5_ebb1_f350_168f,
        0x4020_9d47_07d1_75b2,
        0x5a54_d5cd_cbe9_e985,
        0x5d66_3d8d_fece_b53b,
    ];
    let mut rng = Rng::new(COUNTING_SEED);
    for value in expected_u64 {
        assert_eq!(rng.below(HALF_REJECT_BOUND), value);
    }

    let expected_u8 = [33, 27, 159, 180, 126, 27, 133, 49, 10, 186, 45, 156, 99, 28, 101, 41];
    let mut rng = Rng::new(COUNTING_SEED);
    for value in expected_u8 {
        assert_eq!(rng.below(200u8), value);
    }

    let expected_u32 = [6, 4, 2, 2, 6, 1, 4, 0, 4, 3, 4, 4, 1, 4, 2, 1];
    let mut rng = Rng::new(COUNTING_SEED);
    for value in expected_u32 {
        assert_eq!(rng.below(7u32), value);
    }
}

#[test]
fn below_stays_within_bound() {
    let mut rng = Rng::new([3; 32]);
    for _ in 0..1000 {
        assert!(rng.below(10u8) < 10);
        assert!(rng.below(u8::MAX) < u8::MAX);
        assert!(rng.below(1000u16) < 1000);
        assert!(rng.below(3u32) < 3);
        assert!(rng.below(HALF_REJECT_BOUND) < HALF_REJECT_BOUND);
        assert!(rng.below(u64::MAX) < u64::MAX);
        assert!(rng.below(17usize) < 17);
    }
}

#[test]
fn below_one_is_zero() {
    let mut rng = Rng::new([5; 32]);
    for _ in 0..100 {
        assert_eq!(rng.below(1u8), 0);
        assert_eq!(rng.below(1u64), 0);
        assert_eq!(rng.below(1usize), 0);
    }
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "bound != 0")]
fn below_zero_asserts_in_debug() {
    let _ = Rng::new([5; 32]).below(0u32);
}

#[test]
#[cfg(not(debug_assertions))]
fn below_zero_returns_zero_in_release() {
    let mut rng = Rng::new([5; 32]);
    assert_eq!(rng.below(0u32), 0);
    assert_eq!(rng.below(0u64), 0);
    assert_eq!(rng.below(0usize), 0);
}

#[test]
fn below_is_roughly_uniform() {
    // 6 个桶各期望 10000 次，标准差约 91；±500 远超随机波动，只会被系统性偏差触发。
    let mut rng = Rng::new([9; 32]);
    let mut buckets = [0u32; 6];
    for _ in 0..60000 {
        buckets[usize::from(rng.below(6u8))] += 1;
    }
    for count in buckets {
        assert!((9500..=10500).contains(&count), "bucket count {count}");
    }
}

#[test]
fn outputs_do_not_repeat() {
    let mut rng = Rng::new([9; 32]);
    let n = 10000;
    let set: HashSet<u64> = (0..n).map(|_| rng.random()).collect();
    assert_eq!(set.len(), n);
}

#[test]
fn all_bits_exercised() {
    let mut rng = Rng::new([7; 32]);
    let or_all = (0..1000).fold(0u64, |acc, _| acc | rng.random::<u64>());
    assert_eq!(or_all, u64::MAX);
}
