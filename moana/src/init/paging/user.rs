// SPDX-License-Identifier: Apache-2.0
//! 建立根任务的页表并枚举初始映射。

use moa_boot::{BootInfo, PAGE_SIZE, PGD_SIZE, PT_ENTRIES, SegmentFlags};
use moa_uapi::{CapRights, PhysAddr, VmAttributes};

use super::builder::{PageTables, alloc_table};
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::init::memblock::{MemBlockError, Memblock, Result};

pub(crate) struct RootPages {
    pub(crate) pgd: PhysAddr,
    pub(crate) stack_page: PhysAddr,
    pub(crate) ipc_page: PhysAddr,
    pub(crate) ipc_address: u64,
}

impl RootPages {
    /// 按起始虚拟地址遍历根表以下的页表和 Frame，同地址的父表先于子表。
    ///
    /// # Safety
    /// 内核 RAM 窗口须覆盖所有页表页，遍历期间根任务页表须保持有效且不变。
    #[moa_sec_macros::init]
    pub(crate) unsafe fn visit_mappings<C: KernelConfig>(
        &self,
        mut visit: impl FnMut(PhysAddr, u64, u32),
    ) {
        // SAFETY: 根表来自已完成的建表，调用者保证其页表可经 RAM 窗口读取。
        unsafe { visit_user_table::<C>(self.pgd, 0, PGD_SIZE.ilog2(), &mut visit) }
    }
}

#[moa_sec_macros::init]
unsafe fn visit_user_table<C: KernelConfig>(
    table: PhysAddr,
    base: u64,
    bits: u32,
    visit: &mut impl FnMut(PhysAddr, u64, u32),
) {
    // SAFETY: 表页已初始化并由启动代码独占，下一级地址来自建表时写入的描述符。
    unsafe {
        let entries = arch::phys_to_virt::<C>(table) as *const u64;
        for index in 0..PT_ENTRIES {
            let entry = Descriptor::from(entries.add(index).read_volatile());
            if !entry.valid() {
                continue;
            }
            let address = base + ((index as u64) << bits);
            let physical = PhysAddr::from(entry.output());
            let is_table = entry.is_table(bits);
            if !is_table {
                assert_eq!(bits, PAGE_SIZE.ilog2());
            }
            visit(physical, address, bits);
            if is_table {
                visit_user_table::<C>(physical, address, bits - PT_ENTRIES.ilog2(), visit);
            }
        }
    }
}

/// 建立根任务页表，分别映射用户栈与 IPC buffer 后备页。
///
/// # Safety
/// 内核 RAM 窗口覆盖本核私有 RAM，所有镜像和在用页表都已预留。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_root_vspace<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
) -> Result<RootPages> {
    const READ_WRITE: CapRights = CapRights::READ.union(CapRights::WRITE);
    const TEXT: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), CapRights::READ, VmAttributes::DEFAULT).unwrap();
    const RODATA: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), CapRights::READ, VmAttributes::UXN).unwrap();
    const DATA: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), READ_WRITE, VmAttributes::UXN).unwrap();
    const EXECUTABLE_STACK: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), READ_WRITE, VmAttributes::DEFAULT).unwrap();

    let root = &boot.root_task;
    let mut segments =
        [(&root.text, TEXT), (&root.rodata, RODATA), (&root.data, DATA), (&root.bss, DATA)];
    // SAFETY: 本次启动分配均只使用已由 RAM 窗口映射的空闲物理页。
    let pgd = unsafe { alloc_table::<C>(memblock)? };
    let mut tables = PageTables::<C>::new(pgd, memblock);
    // 从零页之后选取第一张空闲虚拟页作为 IPC buffer。
    let mut ipc_address = PAGE_SIZE;
    // 段表固定四项，直接排序使代码随根任务建表一并回收。
    for index in 1..segments.len() {
        let mut slot = index;
        while slot > 0 && segments[slot - 1].0.vaddr > segments[slot].0.vaddr {
            segments.swap(slot - 1, slot);
            slot -= 1;
        }
    }
    for (segment, page) in segments {
        tables.user_segment(segment, page)?;
        if segment.len != 0 && moa_align::align_down(segment.vaddr, PAGE_SIZE) <= ipc_address {
            ipc_address =
                ipc_address.max(moa_align::align_up(segment.vaddr + segment.len, PAGE_SIZE));
        }
    }
    if ipc_address >= root.stack.base {
        return Err(MemBlockError::NoMemory);
    }
    // SAFETY: IPC 页由本核独占，映射给用户前清零。
    let ipc_page = unsafe { alloc_table::<C>(tables.memblock)? };
    tables.user_page(ipc_address, ipc_page, DATA)?;
    let stack =
        if root.stack.flags.contains(SegmentFlags::EXECUTE) { EXECUTABLE_STACK } else { DATA };
    let mut va = root.stack.base;
    let last_page = root.stack.top - PAGE_SIZE;
    while va < last_page {
        // SAFETY: 新的栈页清零后仅映射给本核根任务。
        let pa = unsafe { alloc_table::<C>(tables.memblock)? };
        tables.user_page(va, pa, stack)?;
        va += PAGE_SIZE;
    }
    // SAFETY: 最高页来自本核独占分配，启动信息发布前保持清零。
    let stack_page = unsafe { alloc_table::<C>(tables.memblock)? };
    tables.user_page(last_page, stack_page, DATA)?;
    Ok(RootPages { pgd, stack_page, ipc_page, ipc_address })
}
