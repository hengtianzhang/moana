//! 为演示退出回调的程序登记生命周期钩子。

/// 在使用 `qruntime` 的退出示例中登记构造和析构，生成私有的 `exit_lifecycle` 模块。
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

                // SAFETY: 根任务的启动参数指向有效的 RootBootInfo。
                let info = unsafe { $crate::boot_info() };
                if u64::from(cpu) + 1 == info.cpu_count {
                    // SAFETY: 各核已提交退出消息，启动能力允许整机关机。
                    unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) }
                        .expect("power off QEMU");
                }

                // SAFETY: 本核的退出回调已结束，最后一个输出的核负责关机。
                unsafe { cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())) }
                    .expect("suspend completed root task");
                unreachable!("the completed root task was resumed")
            }
        }
    };
}
