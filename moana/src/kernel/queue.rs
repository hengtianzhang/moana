// SPDX-License-Identifier: Apache-2.0
//! TCB 内嵌的双向链接。队列类型在编译期选定所使用的链接字段。

use core::marker::PhantomData;
use core::ptr;

use crate::object::Tcb;

#[repr(C)]
#[derive(Debug)]
pub(crate) struct ThreadLinks {
    pub(crate) previous: *mut Tcb,
    pub(crate) next: *mut Tcb,
}

impl ThreadLinks {
    pub(crate) const EMPTY: Self = Self { previous: ptr::null_mut(), next: ptr::null_mut() };
}

pub(crate) trait Link {
    unsafe fn links(thread: *mut Tcb) -> *mut ThreadLinks;
}

macro_rules! thread_link {
    ($name:ident, $field:ident) => {
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum $name {}

        impl Link for $name {
            #[inline(always)]
            unsafe fn links(thread: *mut Tcb) -> *mut ThreadLinks {
                // SAFETY: 调用方保证 thread 指向存活的 TCB。
                unsafe { &raw mut (*thread).$field }
            }
        }
    };
}

thread_link!(Wait, wait_links);
thread_link!(Ready, ready_links);
thread_link!(Release, release_links);
thread_link!(Badge, badge_links);

/// 调用方独占环中节点，并在成员被摘除前保持其地址稳定。
pub(crate) trait Ring: Link {
    #[inline(always)]
    unsafe fn singleton(thread: *mut Tcb) {
        unsafe { Self::links(thread).write(ThreadLinks { previous: thread, next: thread }) };
    }

    #[inline(always)]
    unsafe fn insert_before(next: *mut Tcb, thread: *mut Tcb) {
        unsafe {
            let previous = (*Self::links(next)).previous;
            Self::links(thread).write(ThreadLinks { previous, next });
            (*Self::links(previous)).next = thread;
            (*Self::links(next)).previous = thread;
        }
    }

    /// 摘下节点并返回原后继。单节点环的原后继就是该节点。
    #[inline(always)]
    unsafe fn remove(thread: *mut Tcb) -> *mut Tcb {
        unsafe {
            let links = Self::links(thread);
            let next = (*links).next;
            if next != thread {
                let previous = (*links).previous;
                (*Self::links(previous)).next = next;
                (*Self::links(next)).previous = previous;
            }
            links.write(ThreadLinks::EMPTY);
            next
        }
    }
}

impl Ring for Ready {}

impl Ring for Badge {}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ThreadQueue<L> {
    pub(crate) head: *mut Tcb,
    pub(crate) tail: *mut Tcb,
    link: PhantomData<L>,
}

impl<L: Link> ThreadQueue<L> {
    pub(crate) const EMPTY: Self =
        Self { head: ptr::null_mut(), tail: ptr::null_mut(), link: PhantomData };

    /// 把一段链接到指定前驱和后继之间。单节点时 first 和 last 相等。
    #[inline(always)]
    pub(crate) unsafe fn insert_between(
        &mut self,
        previous: *mut Tcb,
        next: *mut Tcb,
        first: *mut Tcb,
        last: *mut Tcb,
    ) {
        // SAFETY: 调用方独占所有节点，段内链接有效。
        unsafe {
            (*L::links(first)).previous = previous;
            (*L::links(last)).next = next;
            if previous.is_null() {
                self.head = first;
            } else {
                (*L::links(previous)).next = first;
            }
            if next.is_null() {
                self.tail = last;
            } else {
                (*L::links(next)).previous = last;
            }
        }
    }

    /// 摘除节点。已知是队首时，调用方直接传入空前驱。
    #[inline(always)]
    pub(crate) unsafe fn unlink(&mut self, thread: *mut Tcb, previous: *mut Tcb) {
        // SAFETY: thread 在队列中，previous 是其当前前驱。
        unsafe {
            let links = L::links(thread);
            let next = (*links).next;
            if previous.is_null() {
                self.head = next;
            } else {
                (*L::links(previous)).next = next;
                (*links).previous = ptr::null_mut();
            }
            if next.is_null() {
                self.tail = previous;
            } else {
                (*L::links(next)).previous = previous;
                (*links).next = ptr::null_mut();
            }
        }
    }
}

pub(crate) type WaitQueue = ThreadQueue<Wait>;

pub(crate) type ReadyQueue = ThreadQueue<Ready>;
