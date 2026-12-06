//! 每线程 IPC buffer 的固定内存布局。

use core::mem::{align_of, size_of};

use moa_sizes::Sizes;

use crate::{AnyObject, Badge, CNode, Cap};

/// 每线程一块的 IPC buffer，大小和对齐均为 1 KiB。
///
/// 消息最多为 122 个字，包含 MR0–MR3 这 4 个寄存器消息字，位于 `x2`–`x5`。
/// MR4–MR121 通过 `msg[4..122]` 传输，最多 118 个字，数组下标始终对应 MR 编号。
/// 普通 IPC 消息传输不访问 `msg[0..4]`，用户态封装可将这些槽用于暂存寄存器消息字。
/// 暂存槽不会自动与寄存器同步，采用这种封装时调用桩须显式搬运。
/// TCB 和 FP 的寄存器读写直接访问 `msg[start..start + count]`，包括范围内的前四槽。
///
/// 用户态分配并映射 [`Frame`](crate::Frame)，再把缓冲区地址与能力交给线程对象。
/// 内核凭 Frame 能力访问后备内存，根任务的缓冲区由内核启动时创建。
/// 用户态通过 [`from_ptr`](Self::from_ptr) 借用用户映射中的缓冲区，
/// 内核则传入同一 Frame 在内核地址空间中的映射指针；地址转换不建立映射或绑定线程。
/// 新内存可通过 [`init`](Self::init) 原地初始化，已有消息则直接借用，避免清除内容。
/// 用户态必须保证内核访问期间的内存有效性，并避免冲突的引用或并发访问。
/// 本类型不包含同步或内存分配操作，也不提供整块缓冲区的隐式复制。
// `repr(align)` 只接受整数字面量；末尾断言核验其与 `usize::SZ_1K` 一致。
#[repr(C, align(1024))]
#[derive(Debug)]
pub struct IpcBuffer {
    /// 消息槽，偏移 `0x000`，下标就是 MR 编号；前四槽的用途见类型文档。
    pub msg: [u64; 122],
    /// 附带的能力地址或接收时解包出的 badge，偏移 `0x3d0`。
    pub caps_or_badges: [u64; 3],
    /// 接收槽的 [`CNode`] 能力地址，偏移 `0x3e8`。
    pub receive_cnode: Cap<CNode>,
    /// 接收槽的索引，偏移 `0x3f0`。
    pub receive_index: u64,
    /// 解析接收槽索引的位数，偏移 `0x3f8`。
    pub receive_depth: u64,
}

impl IpcBuffer {
    /// 缓冲区的字节对齐要求。
    pub const ALIGN: usize = usize::SZ_1K;
    /// 缓冲区的字节数。
    pub const SIZE: usize = usize::SZ_1K;

    /// 从当前地址空间中的映射指针借用缓冲区，保留原有内容。
    ///
    /// # Safety
    ///
    /// `ptr` 必须非空、按 [`ALIGN`](Self::ALIGN) 对齐，并指向已初始化的完整缓冲区。
    /// 返回引用的有效期内，映射须保持可读写，且调用方必须独占访问这块物理内存，
    /// 包括它的其他映射别名；不能有并发的内核访问或冲突的 Rust 引用。
    /// 用户态借用必须在发起可能访问此缓冲区的系统调用前结束。
    #[inline(always)]
    pub const unsafe fn from_ptr<'a>(ptr: *mut Self) -> &'a mut Self {
        // SAFETY: 调用方保证完整初始化、有效映射、对齐和返回引用有效期内的独占访问。
        unsafe { &mut *ptr }
    }

    /// 在映射内存中清零整个缓冲区，返回对原地址的借用。
    ///
    /// 固定写入 [`SIZE`](Self::SIZE) 字节，不分配内存，也不创建临时缓冲区。
    /// 接收能力前，调用方应通过 [`set_receive_path`](Self::set_receive_path) 设置接收槽。
    ///
    /// # Safety
    ///
    /// 除允许缓冲区尚未初始化外，`ptr` 须满足 [`from_ptr`](Self::from_ptr) 的所有要求。
    /// 调用期间必须独占整块可写内存，已有内容会被覆盖。
    #[inline]
    pub const unsafe fn init<'a>(ptr: *mut Self) -> &'a mut Self {
        // SAFETY: 调用方保证整块内存可写且独占；所有字段的全零位模式均有效。
        unsafe {
            ptr.write_bytes(0, 1);
            Self::from_ptr(ptr)
        }
    }

    /// 读取缓冲区中的消息槽，只读内存，不读取当前寄存器。
    ///
    /// # Panics
    ///
    /// `index` 不在 `0..122` 内时 panic。
    #[inline(always)]
    pub const fn mr(&self, index: usize) -> u64 {
        self.msg[index]
    }

    /// 写入缓冲区中的消息槽，只写内存，不设置当前寄存器。
    ///
    /// # Panics
    ///
    /// `index` 不在 `0..122` 内时 panic。
    #[inline(always)]
    pub const fn set_mr(&mut self, index: usize, value: u64) {
        self.msg[index] = value;
    }

    /// 按能力地址读取附带能力槽，不检查对象类型或权限。
    ///
    /// # Panics
    ///
    /// `index` 不在 `0..3` 内时 panic。
    #[inline(always)]
    pub const fn cap(&self, index: usize) -> Cap<AnyObject> {
        Cap::from(self.caps_or_badges[index])
    }

    /// 设置发送时附带的能力地址，消息头的 `extra_caps` 由调用方另行填写。
    ///
    /// # Panics
    ///
    /// `index` 不在 `0..3` 内时 panic。
    #[inline(always)]
    pub const fn set_cap<T>(&mut self, index: usize, cap: Cap<T>) {
        self.caps_or_badges[index] = cap.value();
    }

    /// 按 badge 读取能力与 badge 共用的槽，含义由消息头的 `caps_unwrapped` 指定。
    ///
    /// # Panics
    ///
    /// `index` 不在 `0..3` 内时 panic。
    #[inline(always)]
    pub const fn badge(&self, index: usize) -> Badge {
        Badge::from(self.caps_or_badges[index])
    }

    /// 写入解包后的 badge，消息头的 `caps_unwrapped` 由调用方另行填写。
    ///
    /// # Panics
    ///
    /// `index` 不在 `0..3` 内时 panic。
    #[inline(always)]
    pub const fn set_badge(&mut self, index: usize, badge: Badge) {
        self.caps_or_badges[index] = badge.value();
    }

    /// 返回能力接收槽的根节点、索引和解析位数。
    #[inline(always)]
    pub const fn receive_path(&self) -> (Cap<CNode>, u64, u64) {
        (self.receive_cnode, self.receive_index, self.receive_depth)
    }

    /// 设置能力接收槽的根节点、索引和解析位数，不执行能力路径查找。
    #[inline(always)]
    pub const fn set_receive_path(&mut self, cnode: Cap<CNode>, index: u64, depth: u64) {
        self.receive_cnode = cnode;
        self.receive_index = index;
        self.receive_depth = depth;
    }
}

const _: () = {
    assert!(size_of::<IpcBuffer>() == IpcBuffer::SIZE);
    assert!(align_of::<IpcBuffer>() == IpcBuffer::ALIGN);
};
