//! 初始化期间写入、发布后只读的值，适用于用户态及内核。
//!
//! 读取是普通 load，不检查状态、不执行原子操作。调用方负责串行初始化和发布；
//! 与初始化重叠的读取、不合法的引用别名仍是未定义行为。
//! 状态位仅供写入和析构管理所有权，不参与读路径，也不表示已经跨线程发布。

use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;

/// 外部同步的初始化存储。未初始化的实例可安全析构，已初始化的值在析构时释放。
///
/// `repr(C)` 保证 value 位于偏移 0；内核启动汇编会直接读取标量实例的首字段。
#[derive(Debug)]
#[repr(C)]
pub struct InitOnce<T> {
    value: UnsafeCell<MaybeUninit<T>>,
    initialized: Cell<bool>,
}

// SAFETY: T 可跨线程转移与共享，unsafe 访问契约保证串行写入、发布及引用有效期。
unsafe impl<T: Send + Sync> Sync for InitOnce<T> {}

impl<T> InitOnce<T> {
    /// 使用有效的初始值构造；初始化期间 set 会释放被替换的初始值。
    pub const fn new(initial: T) -> Self {
        Self { value: UnsafeCell::new(MaybeUninit::new(initial)), initialized: Cell::new(true) }
    }

    /// 构造未初始化的存储；读取前必须先 set。
    pub const fn uninit() -> Self {
        Self { value: UnsafeCell::new(MaybeUninit::uninit()), initialized: Cell::new(false) }
    }

    /// 在串行初始化期间写入，释放此前已初始化的值。
    ///
    /// # Safety
    /// 不得有并发访问或指向旧值的存活引用。再次写入前必须结束所有旧借用并排除读者。
    /// 跨线程读取必须通过外部同步发生在初始化完成之后。
    #[inline(always)]
    pub unsafe fn set(&self, v: T) {
        // SAFETY: 调用方保证独占访问；MaybeUninit 的旧内容可以尚未初始化。
        let mut old = unsafe { self.value.get().replace(MaybeUninit::new(v)) };
        if self.initialized.replace(true) {
            // SAFETY: 状态位为 true 时旧值有效。先存入新值，旧值析构 panic 也不影响有效性。
            unsafe { old.assume_init_drop() };
        }
    }

    /// 读取值；不检查状态，不提供同步。
    ///
    /// # Safety
    /// 值必须已经初始化，先前写入 happens-before 本次读取，且读取期间没有写入。
    #[inline(always)]
    pub unsafe fn get(&self) -> T
    where
        T: Copy,
    {
        // SAFETY: 调用方保证值有效且读取无竞争。
        unsafe { *self.get_ref() }
    }

    /// 取得只读引用；不检查状态，不提供同步。
    ///
    /// # Safety
    /// 值必须已经初始化，先前写入 happens-before 本次读取；返回引用存活期间不得写入。
    #[inline(always)]
    pub unsafe fn get_ref(&self) -> &T {
        // SAFETY: 调用方保证已初始化、已发布且借用期间不再修改。
        unsafe { (*self.value.get()).assume_init_ref() }
    }
}

impl<T> Drop for InitOnce<T> {
    fn drop(&mut self) {
        if *self.initialized.get_mut() {
            // SAFETY: 独占 self 且状态位为 true，槽中恰有一个有效值。
            unsafe { self.value.get_mut().assume_init_drop() };
        }
    }
}
