//! 基于 `ChaCha20` 的随机数生成器
//!
//! [`Rng`] 是普通值类型，状态由调用方持有，本 crate 不含全局状态、原子操作或锁。
//! 多核或多线程使用时，由调用方按 CPU 或线程各持一个实例，或自行加锁串行化。
//!
//! 输出流不泄露内部状态，也不能据此推知此前或此后的输出。每生成一个 64 字节分组，
//! 前 32 字节立即替换密钥，其余 32 字节作为输出缓冲，已取出的字节随即清零：
//! 即使某一时刻的状态泄露，也推不回此前已输出的随机数。安全性完全取决于种子的熵；
//! 种子可被猜测时，输出同样可被预测。
//!
//! 每个分组约需数百个周期，取数时多数调用只从缓冲区复制，
//! 每 32 字节有一次调用承担分组生成的开销，单次耗时因此不均匀。

#![no_std]

use core::fmt;

use sealed::Sealed;

/// 可由 [`Rng`] 生成的无符号整数类型。
///
/// 已为 `u8`、`u16`、`u32`、`u64` 与 `usize` 实现；
/// 该 trait 已封闭，外部不能实现，也不能调用其内部方法。
pub trait Uint: Sealed {}

mod sealed {
    use super::Rng;

    /// 各类型的取数实现；位于私有模块，外部无法命名与调用。
    pub trait Sealed: Copy {
        /// 从输出流取恰好本类型宽度的字节，按小端组成数值。
        fn generate(rng: &mut Rng) -> Self;
        /// 见 [`Rng::below`]。
        fn below(rng: &mut Rng, bound: Self) -> Self;
    }
}

macro_rules! impl_uint {
    ($($ty:ty => $wide:ty),* $(,)?) => {$(
        impl Sealed for $ty {
            #[inline]
            fn generate(rng: &mut Rng) -> Self {
                let mut bytes = [0; size_of::<$ty>()];
                rng.fill(&mut bytes);
                <$ty>::from_le_bytes(bytes)
            }

            #[inline]
            #[allow(clippy::cast_possible_truncation)]
            fn below(rng: &mut Rng, bound: Self) -> Self {
                debug_assert!(bound != 0);
                // Lemire 乘法区间映射：积的高半部分即结果。
                // 只有低半部分小于 bound 时才可能落入偏差区，常见路径不做除法；
                // bound 为零时不进入拒绝分支，直接得到零。
                let mut product = <$wide>::from(rng.random::<$ty>()) * <$wide>::from(bound);
                if (product as $ty) < bound {
                    // 2^BITS mod bound，即需要拒绝的低半部分个数。
                    let threshold = bound.wrapping_neg() % bound;
                    while (product as $ty) < threshold {
                        product = <$wide>::from(rng.random::<$ty>()) * <$wide>::from(bound);
                    }
                }
                (product >> <$ty>::BITS) as $ty
            }
        }

        impl Uint for $ty {}
    )*};
}

impl_uint!(u8 => u16, u16 => u32, u32 => u64, u64 => u128);

impl Sealed for usize {
    #[inline]
    fn generate(rng: &mut Rng) -> Self {
        let mut bytes = [0; size_of::<usize>()];
        rng.fill(&mut bytes);
        usize::from_le_bytes(bytes)
    }

    #[inline]
    #[allow(clippy::cast_possible_truncation)]
    fn below(rng: &mut Rng, bound: Self) -> Self {
        // usize 不宽于 64 位，结果小于 bound，转回 usize 不会截断。
        <u64 as Sealed>::below(rng, bound as u64) as usize
    }
}

impl Uint for usize {}

/// 输出缓冲字节数：每个分组扣除替换密钥的 32 字节后剩余的部分。
const BUF_LEN: usize = 32;

/// 混合种子时分组输入的域常量，与生成输出的分组（全零）区分。
const MIX_DOMAIN: u32 = 0x6d69_7800;

/// `ChaCha20` 随机数生成器。
///
/// 不实现 `Clone`：复制实例会让两处得到相同的序列。`Debug` 输出不含密钥与缓冲内容。
pub struct Rng {
    key: [u32; 8],
    buf: [u8; BUF_LEN],
    /// 下一个未取出字节在 `buf` 中的位置；等于 `BUF_LEN` 表示缓冲已空。
    pos: usize,
}

impl Rng {
    /// 以 32 字节种子作为初始密钥构造。
    #[must_use]
    pub const fn new(seed: [u8; 32]) -> Self {
        let mut key = [0; 8];
        let mut i = 0;
        while i < 8 {
            key[i] = u32::from_le_bytes([
                seed[i * 4],
                seed[i * 4 + 1],
                seed[i * 4 + 2],
                seed[i * 4 + 3],
            ]);
            i += 1;
        }
        Self { key, buf: [0; BUF_LEN], pos: BUF_LEN }
    }

    /// 用任意长度的熵字节构造，等价于从全零密钥开始 [`mix`](Self::mix) 这些字节。
    #[must_use]
    pub const fn from_seed_bytes(bytes: &[u8]) -> Self {
        let mut rng = Self::new([0; 32]);
        rng.mix(bytes);
        rng
    }

    /// 把熵字节混入当前状态，不替换已有状态。
    ///
    /// 输入按 32 字节分组，尾组补零，空输入按一个零组处理；
    /// 每组异或进密钥后，以带输入长度的专用分组搅拌出新密钥。
    /// 已有状态保密时，即使输入是常量或被猜中，新状态仍不可预测；
    /// 已有状态被猜中时，新状态的不可预测性取决于输入的熵。
    /// 缓冲中尚未取出的字节作废并清零，此后的输出全部来自新密钥。
    pub const fn mix(&mut self, bytes: &[u8]) {
        let len = bytes.len() as u64;
        #[allow(clippy::cast_possible_truncation)]
        let words = [len as u32, (len >> 32) as u32, MIX_DOMAIN, 0];
        let chunks = if bytes.is_empty() { 1 } else { bytes.len().div_ceil(32) };
        let mut chunk = 0;
        while chunk < chunks {
            let mut byte = 0;
            while byte < 32 && chunk * 32 + byte < bytes.len() {
                self.key[byte / 4] ^= (bytes[chunk * 32 + byte] as u32) << ((byte % 4) * 8);
                byte += 1;
            }
            let block = chacha20_block(&self.key, words);
            let mut i = 0;
            while i < 8 {
                self.key[i] = block[i];
                i += 1;
            }
            chunk += 1;
        }
        self.buf = [0; BUF_LEN];
        self.pos = BUF_LEN;
    }

    /// 用随机字节填满 `dst`。
    pub const fn fill(&mut self, dst: &mut [u8]) {
        let mut done = 0;
        while done < dst.len() {
            if self.pos == BUF_LEN {
                self.refill();
            }
            dst[done] = self.buf[self.pos];
            self.buf[self.pos] = 0;
            self.pos += 1;
            done += 1;
        }
    }

    /// 生成 `T` 类型的均匀随机数，从输出流取恰好 `T` 宽度的字节。
    #[inline]
    pub fn random<T: Uint>(&mut self) -> T {
        T::generate(self)
    }

    /// 生成 `[0, bound)` 内的均匀随机数。
    ///
    /// 使用 Lemire 乘法区间映射：常见路径只做一次乘法，仅在可能产生偏差时计算一次取模并拒绝重采样。
    /// 每次采样被拒绝的概率小于 `bound / 2^BITS`，重试次数不固定，不保证固定执行时间。
    ///
    /// # 前置条件
    ///
    /// `bound` 必须非零。该条件只在启用 `debug_assertions` 时检查；
    /// 未启用时返回零，不会引发未定义行为或 panic。
    #[inline]
    pub fn below<T: Uint>(&mut self, bound: T) -> T {
        T::below(self, bound)
    }

    /// 生成下一个分组：前 32 字节替换密钥，后 32 字节装入输出缓冲。
    const fn refill(&mut self) {
        let block = chacha20_block(&self.key, [0; 4]);
        let mut i = 0;
        while i < 8 {
            self.key[i] = block[i];
            let bytes = block[8 + i].to_le_bytes();
            self.buf[i * 4] = bytes[0];
            self.buf[i * 4 + 1] = bytes[1];
            self.buf[i * 4 + 2] = bytes[2];
            self.buf[i * 4 + 3] = bytes[3];
            i += 1;
        }
        self.pos = 0;
    }
}

impl fmt::Debug for Rng {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rng").finish_non_exhaustive()
    }
}

/// `ChaCha20` 分组函数（RFC 8439 §2.3）：`words` 是状态字 12..16，即计数器与随机数。
const fn chacha20_block(key: &[u32; 8], words: [u32; 4]) -> [u32; 16] {
    let mut input = [0; 16];
    // "expand 32-byte k" 的小端字。
    input[0] = 0x6170_7865;
    input[1] = 0x3320_646e;
    input[2] = 0x7962_2d32;
    input[3] = 0x6b20_6574;
    let mut i = 0;
    while i < 8 {
        input[4 + i] = key[i];
        i += 1;
    }
    let mut i = 0;
    while i < 4 {
        input[12 + i] = words[i];
        i += 1;
    }

    let mut x = input;
    let mut round = 0;
    while round < 10 {
        quarter_round(&mut x, 0, 4, 8, 12);
        quarter_round(&mut x, 1, 5, 9, 13);
        quarter_round(&mut x, 2, 6, 10, 14);
        quarter_round(&mut x, 3, 7, 11, 15);
        quarter_round(&mut x, 0, 5, 10, 15);
        quarter_round(&mut x, 1, 6, 11, 12);
        quarter_round(&mut x, 2, 7, 8, 13);
        quarter_round(&mut x, 3, 4, 9, 14);
        round += 1;
    }
    let mut i = 0;
    while i < 16 {
        x[i] = x[i].wrapping_add(input[i]);
        i += 1;
    }
    x
}

/// 四分之一轮（RFC 8439 §2.1），沿用 RFC 的单字母记号。
#[inline(always)]
#[allow(clippy::many_single_char_names)]
const fn quarter_round(x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    x[a] = x[a].wrapping_add(x[b]);
    x[d] = (x[d] ^ x[a]).rotate_left(16);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] = (x[b] ^ x[c]).rotate_left(12);
    x[a] = x[a].wrapping_add(x[b]);
    x[d] = (x[d] ^ x[a]).rotate_left(8);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] = (x[b] ^ x[c]).rotate_left(7);
}

#[cfg(test)]
mod tests {
    use super::chacha20_block;

    fn serialize(block: [u32; 16]) -> [u8; 64] {
        let mut out = [0; 64];
        for (chunk, word) in out.chunks_exact_mut(4).zip(block) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn hex(s: &str) -> [u8; 64] {
        let mut out = [0; 64];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap();
        }
        out
    }

    #[test]
    fn block_matches_rfc8439_section_2_3_2() {
        let mut key = [0; 8];
        for (i, word) in key.iter_mut().enumerate() {
            let b = u8::try_from(i * 4).unwrap();
            *word = u32::from_le_bytes([b, b + 1, b + 2, b + 3]);
        }
        let block = chacha20_block(&key, [1, 0x0900_0000, 0x4a00_0000, 0]);
        let expected = hex("10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e\
             d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e");
        assert_eq!(serialize(block), expected);
    }

    #[test]
    fn block_matches_rfc8439_appendix_a1_vector1() {
        let block = chacha20_block(&[0; 8], [0; 4]);
        let expected = hex("76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7\
             da41597c5157488d7724e03fb8d84a376a43b8f41518a11cc387b669b2ee6586");
        assert_eq!(serialize(block), expected);
    }
}
