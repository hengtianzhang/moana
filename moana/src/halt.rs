// SPDX-License-Identifier: Apache-2.0
//! 内核的本核停机处理。

use crate::arch;

/// 屏蔽本核异常并永久自旋。
#[cold]
#[inline(never)]
pub fn halt() -> ! {
    arch::disable_exceptions();
    loop {
        moa_barrier::cpu_relax();
    }
}
