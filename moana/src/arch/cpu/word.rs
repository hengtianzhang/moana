// SPDX-License-Identifier: Apache-2.0
//! `AArch64` kernel machine word conversion.

/// Convert a 64-bit machine word to a native-aligned address, index, or length.
#[inline(always)]
pub(crate) const fn word_to_usize(word: u64) -> usize {
    usize::from_ne_bytes(word.to_ne_bytes())
}
