//! 加载器的 PSCI 版本查询与起核调用。

use moa_boot::{PsciConduit, PsciFunction};

use crate::config::LoaderConfig;

/// 通过板型配置的调用通道查询 PSCI 固件，确认版本至少为 0.2 后打印版本和通道。
pub(crate) fn psci_init<C: LoaderConfig>() {
    let conduit = C::PSCI_CONDUIT;
    let method = conduit.as_str();
    // SAFETY: 使用板型指定的固件通道，PSCI_VERSION 只查询版本，所有参数均为零。
    let version = unsafe { conduit.validate_version() }.unwrap_or_else(|status| {
        assert!(status >= 0, "PSCI_VERSION via {method} failed: {status}");
        let major = status >> 16;
        let minor = status & i32::from(u16::MAX);
        panic!(
            "PSCI {major}.{minor} via {method} is unsupported, expected a version of at least 0.2"
        );
    });
    let major = version >> 16;
    let minor = version & u32::from(u16::MAX);
    println!("PSCI firmware: version={major}.{minor}, conduit={method}");
}

/// 调用 `PSCI CPU_ON` 启动指定核，返回固件状态码，零表示请求成功。
///
/// # Safety
/// 固件须支持所选调用通道。目标核须处于关闭状态，且入口物理地址须符合 PSCI 约定。
/// 启动方须已准备好共享内存和 `context` 所引用的资源，目标核进入时须参与缓存一致性。
pub(super) unsafe fn cpu_on(
    conduit: PsciConduit,
    affinity: u64,
    entry: usize,
    context: usize,
) -> i32 {
    // SAFETY: 调用方保证 PSCI 通道、目标核、入口和上下文有效。
    unsafe { conduit.invoke(PsciFunction::On, affinity, entry as u64, context as u64) }
}
