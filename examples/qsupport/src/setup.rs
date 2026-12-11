//! 使用根任务启动信息和调用者持有的空槽准备对象、映射和线程。

use core::{ptr, slice};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{
    self, CAP_ADDRESS_BITS, Cap, CapData, CapPath, CapRights, Error, FpContext, Frame, ObjectType,
    SchedContext, SchedContextFlags, SchedParams, Tcb, TcbConfig, Untyped, UntypedOp, VSpace,
    VmAttributes,
};
use moana_std::ipc::Badge;
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::{NSEC_PER_MSEC, TimeNs};

/// 读取本核根任务的启动信息。
///
/// # Safety
/// 启动参数须指向内核交付的 `RootBootInfo`，且头部和尾表在程序整个运行期内有效。
pub unsafe fn boot_info() -> &'static RootBootInfo {
    // SAFETY: 调用者保证启动参数是本根任务收到的有效 BootInfo 指针。
    unsafe { &*ptr::with_exposed_provenance(bootarg()) }
}

/// 把毫秒转换为调度配置使用的纳秒。
pub const fn millis(value: u64) -> TimeNs {
    TimeNs::from(value * NSEC_PER_MSEC)
}

/// 根线程独占的启动资源。
#[derive(Debug)]
pub struct Setup {
    /// 当前根任务的启动信息。
    pub info: &'static RootBootInfo,
    /// 启动内存与 Untyped 能力的对应表。
    pub memory: &'static [BootMemory],
    /// 作为分配来源的私有内存。
    pub private: Cap<Untyped>,
    /// 根 `CNode` 的直接路径，用于 `Retype`。
    pub root: CapPath,
    next: u64,
}

impl Setup {
    /// 从调用者交付的首个空槽开始分配。
    ///
    /// # Panics
    /// 启动信息中没有私有 RAM 时触发。
    ///
    /// # Safety
    /// `info` 须包含本根任务的有效启动尾表。调用者须独占指定槽及 `IPC buffer`。
    pub unsafe fn new(info: &'static RootBootInfo, first_free_slot: u64) -> Self {
        let address = ptr::from_ref(info).addr() + info.memory.offset as usize;
        // SAFETY: 调用者保证启动内存尾表与头部在整个示例中有效。
        let memory = unsafe {
            slice::from_raw_parts::<BootMemory>(
                ptr::with_exposed_provenance(address),
                info.memory.count as usize,
            )
        };
        let private = memory
            .iter()
            .filter(|entry| entry.kind == BootMemoryKind::Private)
            .max_by_key(|entry| entry.range.end.value() - entry.range.start.value())
            .expect("private RAM");
        Self {
            info,
            memory,
            private: Cap::from(private.slot),
            root: CapPath { root: Cap::from(InitialCap::RootCNode.value()), index: 0, depth: 0 },
            next: first_free_slot,
        }
    }

    /// 返回分配结束后的首个空槽。
    pub const fn next_slot(&self) -> u64 {
        self.next
    }

    /// 保留连续的空槽并返回第一个槽号。
    ///
    /// # Panics
    /// 能力槽不足时触发。
    pub const fn slots(&mut self, count: u64) -> u64 {
        let first = self.next;
        let limit = 1 << self.info.cnode_radix;
        assert!(
            first <= limit && count <= limit - first,
            "QEMU example ran out of capability slots"
        );
        self.next += count;
        first
    }

    /// 解析根 `CNode` 中的指定槽位。
    pub const fn path(&self, index: u64) -> CapPath {
        CapPath { root: self.root.root, index, depth: CAP_ADDRESS_BITS }
    }

    /// 派生带 badge 的 Endpoint 或 Notification 能力。
    ///
    /// # Panics
    /// 派生失败时触发。
    ///
    /// # Safety
    /// 源能力须支持 badge，调用者须独占目标空槽与根线程 IPC buffer。
    pub unsafe fn badge<T>(&mut self, source: Cap<T>, rights: CapRights, badge: u64) -> Cap<T> {
        let slot = self.slots(1);
        // SAFETY: 调用者保活源能力，目标槽已由本 Setup 保留。
        unsafe {
            cap::cnode_mint(
                &self.path(slot),
                &self.path(source.value()),
                rights,
                CapData::badge(Badge::from(badge)),
            )
        }
        .expect("mint badged capability");
        Cap::from(slot)
    }

    /// 根任务的地址空间。
    pub const fn vspace() -> Cap<VSpace> {
        Cap::from(InitialCap::RootVSpace.value())
    }

    /// 派生单个私有对象，类型参数须对应 `kind`。
    ///
    /// # Panics
    /// 无法创建对象时触发。
    ///
    /// # Safety
    /// 调用者须独占本 Setup 管理的槽、内存能力及根线程 IPC buffer。
    pub unsafe fn object<T>(&mut self, kind: ObjectType, argument: u64) -> Cap<T> {
        // SAFETY: 调用者独占源能力和目标空槽。
        let slot = unsafe { self.retype(self.private, kind, argument, 1) };
        Cap::from(slot)
    }

    /// 从指定的 Untyped 批量创建对象并返回首个槽号。
    ///
    /// # Panics
    /// 槽位不足或 Retype 失败时触发。
    ///
    /// # Safety
    /// 根线程须独占源 Untyped、目标空槽及 IPC buffer。
    pub unsafe fn retype(
        &mut self,
        source: Cap<Untyped>,
        kind: ObjectType,
        argument: u64,
        count: u64,
    ) -> u64 {
        let slot = self.slots(count);
        // SAFETY: 调用者保活源能力，目标槽从本 Setup 保留。
        unsafe { cap::untyped_retype(source, kind, argument, &self.root, slot, count, 0) }
            .expect("allocate object");
        slot
    }

    /// 从 Untyped 派生并映射连续的 4 KiB 可写页。
    ///
    /// # Panics
    /// 分配、安装页表或映射失败时触发。
    ///
    /// # Safety
    /// 目标地址区间须为空，调用者须独占源能力、槽位和 IPC buffer。
    pub unsafe fn map_pages(
        &mut self,
        source: Cap<Untyped>,
        mut address: u64,
        mut count: u64,
        attrs: VmAttributes,
    ) {
        let vspace = Self::vspace();
        let rights = CapRights::READ | CapRights::WRITE;
        // SAFETY: 调用者保留了完整的地址区间，源 Untyped 和能力槽由本线程管理。
        unsafe {
            while count != 0 {
                let batch = count.min(UntypedOp::MAX_OBJECTS);
                let first = self.retype(source, ObjectType::Page4K, 0, batch);
                for slot in first..first + batch {
                    self.map(Cap::from(slot), vspace, address, rights, attrs);
                    address += u64::SZ_4K;
                }
                count -= batch;
            }
        }
    }

    /// 映射 Frame，按需安装缺少的下级页表。
    ///
    /// # Panics
    /// 无法安装映射时触发。
    ///
    /// # Safety
    /// 目标地址须为空，且本根线程独占相关能力和页表。
    pub unsafe fn map(
        &mut self,
        frame: Cap<Frame>,
        vspace: Cap<VSpace>,
        address: u64,
        rights: CapRights,
        attrs: VmAttributes,
    ) {
        // SAFETY: 调用方保留了空闲的地址区间，并持有根线程的 IPC buffer。
        unsafe {
            loop {
                match cap::page_map(frame, vspace, address, rights, attrs) {
                    Ok(()) => return,
                    Err(Error::FailedLookup { .. }) => {
                        let table = self.object(ObjectType::PageTable, 0);
                        cap::page_table_map(table, vspace, address).expect("map page table");
                    },
                    Err(error) => panic!("map frame at {address:#x}: {error}"),
                }
            }
        }
    }

    /// 分配一张根任务可写、不可执行的 4 KiB 页。
    ///
    /// # Panics
    /// 分配或映射失败时触发。
    ///
    /// # Safety
    /// 指定的页须为空，调用者独占本 Setup 所管理的根线程资源。
    pub unsafe fn page(&mut self, address: u64) -> Cap<Frame> {
        // SAFETY: 调用者保证目标页为空，源 Frame 由此处分配。
        unsafe {
            let frame = self.object(ObjectType::Page4K, 0);
            self.map(
                frame,
                Self::vspace(),
                address,
                CapRights::READ | CapRights::WRITE,
                VmAttributes::UXN,
            );
            frame
        }
    }

    /// 分配独立的线程栈，填写根地址空间内线程的配置。
    ///
    /// # Panics
    /// 分配或映射栈失败时触发。
    ///
    /// # Safety
    /// 栈区须为空且至少一页，入口须遵循 Rust ABI，参数通过 x0 传入。
    pub unsafe fn thread_config(
        &mut self,
        stack: u64,
        pages: u64,
        entry: u64,
        arg0: u64,
    ) -> TcbConfig {
        // SAFETY: 调用者为该线程保留了独占的栈页。
        unsafe { self.map_pages(self.private, stack, pages, VmAttributes::UXN) };
        TcbConfig {
            cnode: self.root.root,
            cnode_data: CapData::from(0),
            vspace: Self::vspace(),
            ipc_buffer: 0,
            buffer_frame: Cap::from(InitialCap::IpcBufferFrame.value()),
            sp: stack + pages * u64::SZ_4K,
            pc: entry,
            arg0,
        }
    }

    /// 分配并绑定普通线程的 FP 上下文。
    ///
    /// # Panics
    /// 分配或绑定失败时触发。
    ///
    /// # Safety
    /// 指定线程须处于挂起状态且尚未绑定 FP 上下文。
    pub unsafe fn bind_fp(&mut self, thread: Cap<Tcb>) -> Cap<FpContext> {
        // SAFETY: 调用者保证该线程可接收全新的 FP 上下文。
        unsafe {
            let fp = self.object(ObjectType::FpContext, 0);
            cap::fp_context_bind(fp, thread).expect("bind FP context");
            fp
        }
    }

    /// 分配并绑定一个 1 ms 的轮转时间片。
    ///
    /// # Panics
    /// 分配、配置或绑定失败时触发。
    ///
    /// # Safety
    /// 指定线程须处于挂起状态且尚未绑定调度上下文。
    pub unsafe fn bind_timeslice(&mut self, thread: Cap<Tcb>) -> Cap<SchedContext> {
        // SAFETY: 调用者保证线程可接收新分配的调度上下文。
        unsafe {
            let sc = self.object(ObjectType::SchedContext, 2);
            let timeslice = millis(1);
            cap::sched_control_configure(
                Cap::from(InitialCap::SchedControl.value()),
                sc,
                &SchedParams {
                    budget: timeslice,
                    period: timeslice,
                    extra_refills: 0,
                    badge: Badge::from(0),
                    flags: SchedContextFlags::empty(),
                },
            )
            .expect("configure timeslice");
            cap::sched_context_bind(sc, thread.into()).expect("bind timeslice");
            sc
        }
    }
}
