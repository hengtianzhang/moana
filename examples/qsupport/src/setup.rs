//! 使用 qruntime 留下的能力槽和启动内存。

use core::{ptr, slice};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{
    self, CAP_ADDRESS_BITS, Cap, CapData, CapPath, CapRights, Error, FpContext, Frame, ObjectType,
    SchedContext, SchedContextFlags, SchedParams, Tcb, TcbConfig, Untyped, VSpace, VmAttributes,
};
use moana_std::ipc::Badge;
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::{NSEC_PER_MSEC, TimeNs};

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
    /// 使用构造函数执行后仍为空的能力槽。
    ///
    /// # Panics
    /// 启动信息中没有私有 RAM 时触发。
    ///
    /// # Safety
    /// 须由 qruntime 初始化后的根线程调用一次，并独占其能力槽及 IPC buffer。
    pub unsafe fn new() -> Self {
        let address = bootarg();
        // SAFETY: 调用者是已启动的根线程，启动内存尾表与头部在整个示例中有效。
        let (info, memory) = unsafe {
            let info = &*ptr::with_exposed_provenance::<RootBootInfo>(address);
            let table = ptr::with_exposed_provenance(address + info.memory.offset as usize);
            (info, slice::from_raw_parts::<BootMemory>(table, info.memory.count as usize))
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
            next: qruntime::first_free_slot(),
        }
    }

    /// 保留连续的空槽并返回第一个槽号。
    pub const fn slots(&mut self, count: u64) -> u64 {
        let first = self.next;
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
        let slot = self.slots(1);
        // SAFETY: 调用者独占源能力和目标空槽。
        unsafe { cap::untyped_retype(self.private, kind, argument, &self.root, slot, 1, 0) }
            .expect("allocate object");
        Cap::from(slot)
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
    /// 栈页须为空，入口须遵循 Rust ABI 并接受 x0 中的一个参数。
    pub unsafe fn thread_config(&mut self, stack: u64, entry: u64, arg0: u64) -> TcbConfig {
        // SAFETY: 调用者为该线程保留了独占的栈页。
        unsafe { self.page(stack) };
        TcbConfig {
            cnode: self.root.root,
            cnode_data: CapData::from(0),
            vspace: Self::vspace(),
            ipc_buffer: 0,
            buffer_frame: Cap::from(InitialCap::IpcBufferFrame.value()),
            sp: stack + u64::SZ_4K,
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
