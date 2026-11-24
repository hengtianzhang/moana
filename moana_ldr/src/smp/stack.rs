//! 加载器每核独占的启动栈。

use moa_sizes::Sizes;

const BOOT_STACK_SIZE: usize = usize::SZ_16K;

/// 启动栈数组的一个栈槽。
#[doc(hidden)]
#[derive(Debug)]
#[repr(C, align(16))]
pub struct __BootStack {
    _bytes: [u8; BOOT_STACK_SIZE],
}

impl __BootStack {
    /// 零初始化的栈槽。
    pub const ZERO: Self = Self { _bytes: [0; BOOT_STACK_SIZE] };
}

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
unsafe extern "C" {
    pub(crate) static __MOANA_LDR_BOOT_STACKS: u8;
}
