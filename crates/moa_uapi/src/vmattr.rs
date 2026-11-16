// SPDX-License-Identifier: Apache-2.0
//! 虚拟内存映射属性。

use moa_bitflags::bitflags;

bitflags! {
    /// 页映射属性，未知位由内核忽略。
    ///
    /// 属性独立于 [`CapRights`](crate::CapRights) 的读写权限。
    /// 未设置 NO_CACHE 或 IO 时使用普通可缓存内存；两位互斥，不能同时设置。
    /// 普通不可缓存内存仍属于 Normal 类型，设备 IO 使用 Device 类型，
    /// 两者具有不同的访问顺序与推测访问规则。Frame 的设备标记不自动选择映射属性。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct VmAttributes: u64 {
        /// 普通不可缓存内存，使用 Normal Non-cacheable 类型。
        const NO_CACHE = 1;
        /// 设备内存，使用 Device-nGnRE 类型，隐含不可缓存、不可执行。
        const IO = 1 << 1;
        /// 禁止用户态执行该页。
        const EXECUTE_NEVER = 1 << 2;
        /// 默认普通可缓存内存，不额外禁止执行。
        const DEFAULT = 0;
    }
}
