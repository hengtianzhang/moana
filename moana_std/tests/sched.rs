//! Platform boundary for scheduling calls.

#[cfg(not(all(target_arch = "aarch64", target_os = "none", target_abi = "")))]
#[test]
#[should_panic(expected = "internal error: entered unreachable code")]
fn unsupported_target_syscall_panics() {
    use moana_std::sched;

    sched::yield_budget();
}
