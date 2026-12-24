//! Register a lifecycle hook for the program to demonstrate exit callbacks.

/// Register construction and destruction callbacks in the `qruntime` exit example, generating a
/// private `exit_lifecycle` module.
#[macro_export]
macro_rules! exit_lifecycle {
    () => {
        mod exit_lifecycle {
            use ::core::fmt::Arguments;
            use ::moana_std::boot::InitialCap;
            use ::moana_std::cap::{self, Cap};

            #[used]
            #[cfg_attr(
                all(target_arch = "aarch64", target_os = "none", target_abi = ""),
                unsafe(link_section = ".init_array")
            )]
            static CONSTRUCTOR: extern "C" fn() = construct;

            #[used]
            #[cfg_attr(
                all(target_arch = "aarch64", target_os = "none", target_abi = ""),
                unsafe(link_section = ".fini_array")
            )]
            static DESTRUCTOR: extern "C" fn() = destruct;

            extern "C" fn construct() {
                ::qruntime::skip_auto_shutdown();
                ::qruntime::print_in_cpu_order(|| {
                    ::qruntime::println!("CPU{}: Run constructor before main", ::qruntime::cpuid());
                });
            }

            pub(super) fn returning(value: &Arguments<'_>) {
                ::qruntime::print_in_cpu_order(|| {
                    ::qruntime::println!("CPU{}: main returns {value}", ::qruntime::cpuid());
                });
            }

            extern "C" fn destruct() {
                ::qruntime::print_in_cpu_order(|| {
                    ::qruntime::println!("CPU{}: Run destructor after main", ::qruntime::cpuid());
                });
            }

            pub(super) fn complete_exit(code: i32) -> ! {
                let cpu = ::qruntime::cpuid();
                ::qruntime::print_in_cpu_order(|| {
                    ::qruntime::println!("CPU{cpu}: Exit callback received status {code}");
                });

                // SAFETY: The startup parameters for the root task point to a valid RootBootInfo.
                let info = unsafe { $crate::boot_info() };
                if u64::from(cpu) + 1 == info.cpu_count {
                    // SAFETY: Each core has submitted exit messages. The capability to shut down
                    // the entire machine is now enabled.
                    unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) }
                        .expect("power off QEMU");
                }

                // SAFETY: The exit callback for this core has completed. The last-output core is
                // responsible for shutdown.
                unsafe { cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())) }
                    .expect("suspend completed root task");
                unreachable!("the completed root task was resumed")
            }
        }
    };
}
