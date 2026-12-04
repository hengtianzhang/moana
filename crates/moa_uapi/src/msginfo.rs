//! 单寄存器 IPC 消息头的固定布局。

use moa_types::newtype;

newtype! {
    /// IPC 消息头，发送和接收时占用 `x1`。
    ///
    /// ```text
    /// +------------------------+------------------+--------------+------------+
    /// | 63                  12 | 11             9 | 8          7 | 6        0 |
    /// |         label          |  caps_unwrapped  |  extra_caps  |   nr_mrs   |
    /// |        52 bits         |      3 bits      |    2 bits    |   7 bits   |
    /// +------------------------+------------------+--------------+------------+
    /// ```
    ///
    /// - `label` 表示用户消息标签、内核对象方法号、操作结果或故障类型。
    /// - `caps_unwrapped` 是接收时被解包为 badge 的附带能力位图。
    /// - `extra_caps` 是发送时的附带能力数量，或接收时实际处理的数量。
    /// - `nr_mrs` 是包含寄存器 MR 的消息字总数。
    ///   字段可表示 0–127，协议最多传输 [`MAX_MRS`](Self::MAX_MRS)（122）个字。
    ///
    /// 各构造函数只保留各字段位宽内的低位，标签语义和能力权限由调用协议处理。
    /// [`from`](Self::from) 保留全部位。
    /// 构造与解码都可能得到大于 [`MAX_MRS`](Self::MAX_MRS) 的长度，
    /// 接收方必须在据此访问 IPC buffer 前按调用协议处理长度。
    pub struct MessageInfo(u64);
}

impl MessageInfo {
    /// 解包标记字段的起始位。
    pub const CAPS_UNWRAPPED_SHIFT: u32 = 9;
    /// 附带能力数量字段的起始位。
    pub const EXTRA_CAPS_SHIFT: u32 = 7;
    /// 标签字段的起始位。
    pub const LABEL_SHIFT: u32 = 12;
    /// 解包位图的最大值。
    pub const MAX_CAPS_UNWRAPPED: u64 = 7;
    /// 最多附带或处理的能力数量。
    pub const MAX_EXTRA_CAPS: u64 = 3;
    /// 标签字段的最大值。
    pub const MAX_LABEL: u64 = (1 << (u64::BITS - Self::LABEL_SHIFT)) - 1;
    /// 一次消息传输的最大消息字数，包含寄存器中的 4 个 MR。
    pub const MAX_MRS: u64 = 122;
    /// MR 数量字段的位宽。
    pub const NR_MRS_BITS: u32 = 7;

    /// 构造无附带能力的消息头。
    #[inline(always)]
    pub const fn new(label: u64, nr_mrs: u64) -> Self {
        Self::pack(label, 0, 0, nr_mrs)
    }

    /// 构造发送消息头，`extra_caps` 为准备发送的能力数量。
    #[inline(always)]
    pub const fn with_caps(label: u64, extra_caps: u64, nr_mrs: u64) -> Self {
        Self::pack(label, 0, extra_caps, nr_mrs)
    }

    /// 构造交付给接收方的消息头。
    /// `caps_unwrapped` 为解包位图，`processed` 和 `nr_mrs` 记录实际处理的能力和消息字数。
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

    /// 返回完整的 52 位标签。
    #[inline(always)]
    pub const fn label(self) -> u64 {
        self.value() >> Self::LABEL_SHIFT
    }

    /// 返回接收时的附带能力解包位图。
    #[inline(always)]
    pub const fn caps_unwrapped(self) -> u64 {
        (self.value() >> Self::CAPS_UNWRAPPED_SHIFT) & Self::MAX_CAPS_UNWRAPPED
    }

    /// 返回附带或实际处理的能力数量。
    #[inline(always)]
    pub const fn extra_caps(self) -> u64 {
        (self.value() >> Self::EXTRA_CAPS_SHIFT) & Self::MAX_EXTRA_CAPS
    }

    /// 返回原始 MR 数量字段，范围为 0–127，可能超过 [`MAX_MRS`](Self::MAX_MRS)。
    #[inline(always)]
    pub const fn nr_mrs(self) -> u64 {
        self.value() & ((1 << Self::NR_MRS_BITS) - 1)
    }
}
