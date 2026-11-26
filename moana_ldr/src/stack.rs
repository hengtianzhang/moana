//! 加载器每核独占的启动栈。

use moa_boot::LOADER_STACK_SIZE;

/// 启动栈数组的一个栈槽。
#[doc(hidden)]
#[derive(Debug)]
#[repr(C, align(16))]
pub struct __BootStack {
    _bytes: [u8; LOADER_STACK_SIZE],
}

impl __BootStack {
    /// 零初始化的栈槽。
    pub const ZERO: Self = Self { _bytes: [0; LOADER_STACK_SIZE] };
}
