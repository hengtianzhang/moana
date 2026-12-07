// SPDX-License-Identifier: Apache-2.0
//! `AArch64` 内核机器字转换。

/// 将 64 位机器字转为同宽的本机地址、下标或长度。
#[inline(always)]
pub(crate) const fn word_to_usize(word: u64) -> usize {
    usize::from_ne_bytes(word.to_ne_bytes())
}
