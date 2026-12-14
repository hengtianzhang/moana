//! 为重复执行相同入口保留一份线程现场配置。

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, ObjectType, Priority, SchedContext, Tcb, TcbConfig};
use moana_std::moa::barrier::cpu_relax;

use super::Setup;

/// 由根线程始终持有的工作线程。
#[derive(Debug)]
pub struct Worker {
    /// 线程能力。
    pub tcb: Cap<Tcb>,
    /// 所绑定的调度上下文。
    pub sc: Cap<SchedContext>,
    config: TcbConfig,
}

impl Worker {
    /// 建立普通线程和执行它所需的资源。
    ///
    /// # Safety
    /// 根线程独占目标栈地址，入口遵循 Rust ABI。运行前须确保其参数有效。
    pub unsafe fn new(setup: &mut Setup, stack: u64, entry: fn(u64) -> !) -> Self {
        // SAFETY: 调用者为新线程保留了栈页及有效入口。
        unsafe {
            let tcb = setup.object(ObjectType::Tcb, 0);
            let config = setup.thread_config(stack, 1, entry as *const () as u64, 0);
            let sc = setup.bind_timeslice(tcb);
            setup.bind_fp(tcb);
            Self { tcb, sc, config }
        }
    }

    /// 配置入口参数后恢复一个已挂起的线程。
    ///
    /// # Panics
    /// 配置或恢复失败时触发。
    ///
    /// # Safety
    /// 参数须在工作线程挂起前保持有效，目标线程不得仍在执行或持有回复。
    pub unsafe fn start(&mut self, arg: u64) {
        self.config.arg0 = arg;
        // SAFETY: 调用者保证目标线程挂起，工作线程的栈和入口保持有效。
        unsafe {
            cap::tcb_configure(self.tcb, &self.config).expect("configure worker");
            cap::tcb_resume(self.tcb).expect("resume worker");
        }
    }

    /// 让工作线程先运行，直到阻塞或用尽时间片。
    ///
    /// # Panics
    /// 无法设置优先级或让出预算时触发。
    ///
    /// # Safety
    /// 根线程须保活工作线程的参数和映射，目标线程的入口应及时进入阻塞调用。
    pub unsafe fn run_until_blocked(&self) {
        // SAFETY: 根线程持有授权 TCB，目标线程已配置并恢复。
        unsafe {
            cap::tcb_set_priority(self.tcb, Cap::from(InitialCap::RootTcb.value()), Priority::MAX)
                .expect("raise worker priority");
            cap::sched_context_yield_to(self.sc).expect("run worker until IPC blocks");
        }
    }
}

/// 等待根线程挂起本线程。
pub fn park() -> ! {
    loop {
        cpu_relax();
    }
}
