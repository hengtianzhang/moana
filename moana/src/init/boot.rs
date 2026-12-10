// SPDX-License-Identifier: Apache-2.0
//! 内核启动顺序及与加载器的交接。

use moa_boot::{BootInfo, KernelBootStatus};

use super::memblock::{self, Memblock};
use super::{paging, root, state};
use crate::config::KernelConfig;
use crate::{arch, config};

/// 向加载器上报内核启动错误并停驻本核。
#[cold]
#[moa_sec_macros::init]
pub(crate) fn boot_panic(bootinfo: &BootInfo, status: KernelBootStatus) -> ! {
    bootinfo.report_kernel_status(status);
    arch::__halt()
}

/// 本核的 Rust 启动入口，完成初始化后移交根任务。
///
/// # Safety
/// 汇编入口须校验启动块头部、安装恒等映射并屏蔽异常。
/// 加载器须保活完整启动块及尾表，直至内核完成读取。
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) unsafe extern "Rust" fn start_kernel<C: KernelConfig>(bootinfo: &BootInfo) -> ! {
    // SAFETY: 加载器按交接协议构造并保活启动块及尾表。
    unsafe { config::check_kernel_config::<C>(bootinfo) };

    let mut memblock = Memblock::new();

    // SAFETY: 加载器提供的启动块和内存区间表有效。
    unsafe { memblock::init_memblock::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: 在用物理页已预留，异常已屏蔽，启动恒等映射仍有效。
    unsafe { paging::init_paging::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: RAM 窗口已安装，在用区间已登记，运行期存储由本核独占。
    unsafe { state::init_runtime::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: 根任务镜像已预留，本核独占分配器和内核状态。
    let mut task = unsafe { root::prepare_root::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    memblock::reclaim_boot_memory(&mut memblock, bootinfo)
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: 分配和回收已完成，根线程、能力槽和栈页均由本核独占。
    let thread = unsafe { root::init_root::<C>(&mut task, &memblock) };

    // SAFETY: 根线程现场和运行期状态均已就绪，没有持有内核状态借用。
    unsafe { arch::begin::<C>(thread) }
}
