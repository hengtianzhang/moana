//! Fixed layout of a single-register IPC message header.

use moa_types::newtype;

newtype! {
    /// IPC message header, occupies `x1` when sending and receiving.
    ///
    /// ```text
    /// +------------------------+------------------+--------------+------------+
    /// | 63                  12 | 11             9 | 8          7 | 6        0 |
    /// |         label          |  caps_unwrapped  |  extra_caps  |   nr_mrs   |
    /// |        52 bits         |      3 bits      |    2 bits    |   7 bits   |
    /// +------------------------+------------------+--------------+------------+
    /// ```
    ///
    /// - `label` identifies an application message, object method, result or fault.
    /// - Bit `i` in `caps_unwrapped` marks a badge in capability slot `i`.
    /// - `extra_caps` counts attached capabilities on send and processed capabilities on receive.
    /// - `nr_mrs` counts all message words, including those in registers.
    ///
    /// Field constructors keep only the low bits that fit each field. [`from`](Self::from) keeps
    /// all 64 bits. The seven-bit length can encode 127 words, but the ABI permits only
    /// [`MAX_MRS`](Self::MAX_MRS) (122). Validate the count before indexing the IPC buffer.
    /// The calling protocol determines label semantics and required rights.
    pub struct MessageInfo(u64);
}

impl MessageInfo {
    /// First bit of the unwrapped badge bitmap.
    pub const CAPS_UNWRAPPED_SHIFT: u32 = 9;
    /// First bit of the capability count.
    pub const EXTRA_CAPS_SHIFT: u32 = 7;
    /// First bit of the label.
    pub const LABEL_SHIFT: u32 = 12;
    /// Mask for the three unwrapped badge bits.
    pub const MAX_CAPS_UNWRAPPED: u64 = 7;
    /// Maximum number of capabilities that can be attached or processed.
    pub const MAX_EXTRA_CAPS: u64 = 3;
    /// Largest representable label.
    pub const MAX_LABEL: u64 = (1 << (u64::BITS - Self::LABEL_SHIFT)) - 1;
    /// Maximum number of message words in a single message transfer, including
    /// the 4 MRs in the registers.
    pub const MAX_MRS: u64 = 122;
    /// Number of bits for the MR count field.
    pub const NR_MRS_BITS: u32 = 7;

    /// Build a header with no attached capabilities.
    #[inline(always)]
    pub const fn new(label: u64, nr_mrs: u64) -> Self {
        Self::pack(label, 0, 0, nr_mrs)
    }

    /// Build a send header with `extra_caps` attached capabilities.
    #[inline(always)]
    pub const fn with_caps(label: u64, extra_caps: u64, nr_mrs: u64) -> Self {
        Self::pack(label, 0, extra_caps, nr_mrs)
    }

    /// Build a receive header from the unwrapped badge bitmap, the number of capabilities
    /// processed and the number of words delivered.
    #[inline(always)]
    pub const fn received(label: u64, caps_unwrapped: u64, processed: u64, nr_mrs: u64) -> Self {
        Self::pack(label, caps_unwrapped, processed, nr_mrs)
    }

    #[inline(always)]
    const fn pack(label: u64, caps_unwrapped: u64, extra_caps: u64, nr_mrs: u64) -> Self {
        Self::from(
            (label << Self::LABEL_SHIFT)
                | ((caps_unwrapped & Self::MAX_CAPS_UNWRAPPED) << Self::CAPS_UNWRAPPED_SHIFT)
                | ((extra_caps & Self::MAX_EXTRA_CAPS) << Self::EXTRA_CAPS_SHIFT)
                | (nr_mrs & ((1 << Self::NR_MRS_BITS) - 1)),
        )
    }

    /// Return the 52-bit label.
    #[inline(always)]
    pub const fn label(self) -> u64 {
        self.value() >> Self::LABEL_SHIFT
    }

    /// Return the bitmap of capabilities unwrapped into badges.
    #[inline(always)]
    pub const fn caps_unwrapped(self) -> u64 {
        (self.value() >> Self::CAPS_UNWRAPPED_SHIFT) & Self::MAX_CAPS_UNWRAPPED
    }

    /// Returns the number of capabilities attached or actually processed.
    #[inline(always)]
    pub const fn extra_caps(self) -> u64 {
        (self.value() >> Self::EXTRA_CAPS_SHIFT) & Self::MAX_EXTRA_CAPS
    }

    /// Return the original MR count field, ranging from 0–127, which may exceed
    /// [`MAX_MRS`](Self::MAX_MRS).
    #[inline(always)]
    pub const fn nr_mrs(self) -> u64 {
        self.value() & ((1 << Self::NR_MRS_BITS) - 1)
    }
}
