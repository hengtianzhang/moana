//! Keep a thread context configuration for reusing the same entry point.

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, ObjectType, Priority, SchedContext, Tcb, TcbConfig};
use moana_std::moa::barrier::cpu_relax;

use super::Setup;

/// Worker threads held by the root thread.
#[derive(Debug)]
pub struct Worker {
    /// Thread capability.
    pub tcb: Cap<Tcb>,
    /// The bound scheduling context.
    pub sc: Cap<SchedContext>,
    config: TcbConfig,
}

impl Worker {
    /// Establish resources for a regular thread and its execution.
    ///
    /// # Safety
    ///
    /// The root thread exclusively owns the target stack address, with entry following the Rust
    /// ABI. Parameters must be valid prior to execution.
    pub unsafe fn new(setup: &mut Setup, stack: u64, entry: fn(u64) -> !) -> Self {
        // SAFETY: The caller retains the stack pages and valid entry point for the new thread.
        unsafe {
            let tcb = setup.object(ObjectType::Tcb, 0);
            let config = setup.thread_config(stack, 1, entry as *const () as u64, 0);
            let sc = setup.bind_timeslice(tcb);
            setup.bind_fp(tcb);
            Self { tcb, sc, config }
        }
    }

    /// Restore a suspended thread after configuring entry parameters.
    ///
    /// # Panics
    ///
    /// Panics if configuration or resume fails.
    ///
    /// # Safety
    ///
    /// Parameters must remain valid before the worker thread is suspended, and the target thread
    /// must not be still executing or holding a reply.
    pub unsafe fn start(&mut self, arg: u64) {
        self.config.arg0 = arg;
        // SAFETY: The caller guarantees that the target thread is suspended, and the worker
        // thread's stack and entry point remain valid.
        unsafe {
            cap::tcb_configure(self.tcb, &self.config).expect("configure worker");
            cap::tcb_resume(self.tcb).expect("resume worker");
        }
    }

    /// Let the worker thread run first, until it blocks or exhausts its time slice.
    ///
    /// # Panics
    ///
    /// Triggers when priority cannot be set or budget cannot be yielded.
    ///
    /// # Safety
    ///
    /// The root thread must keep the worker's arguments and mappings alive. The target entry point
    /// should promptly make a blocking call.
    pub unsafe fn run_until_blocked(&self) {
        // SAFETY: The root thread holds the authorized TCB. The target thread
        // is configured and resumed.
        unsafe {
            cap::tcb_set_priority(self.tcb, Cap::from(InitialCap::RootTcb.value()), Priority::MAX)
                .expect("raise worker priority");
            cap::sched_context_yield_to(self.sc).expect("run worker until IPC blocks");
        }
    }
}

/// Wait for the root thread to suspend this thread.
pub fn park() -> ! {
    loop {
        cpu_relax();
    }
}
