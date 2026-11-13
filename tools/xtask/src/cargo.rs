//! 下游 Cargo 命令的创建。

use std::env;
use std::process::Command;

/// 创建一条调用当前工具链 Cargo 的命令。
///
/// 优先使用环境变量 `CARGO`（由 Cargo 启动时注入），否则使用编译本 crate 的 Cargo。
/// 由 `cargo run` 启动的工具会继承上层包的身份变量（`CARGO_PKG_*` 等），这里一并清除，
/// 避免下游构建因启动方式不同而失效重编。
pub(crate) fn command() -> Command {
    let program = env::var_os("CARGO").unwrap_or_else(|| env!("CARGO").into());
    let mut command = Command::new(program);
    for (key, _) in env::vars_os() {
        if key.to_str().is_some_and(is_package_identity) {
            command.env_remove(key);
        }
    }
    command
}

/// 是否为 Cargo 为“当前包”注入的身份变量。
fn is_package_identity(key: &str) -> bool {
    key.starts_with("CARGO_PKG_")
        || key.starts_with("CARGO_MANIFEST_")
        || key.starts_with("CARGO_BIN_")
        || key == "CARGO_CRATE_NAME"
        || key == "CARGO_PRIMARY_PACKAGE"
}

#[cfg(test)]
mod tests {
    use super::is_package_identity;

    #[test]
    fn only_package_identity_is_removed() {
        assert!(is_package_identity("CARGO_PKG_NAME"));
        assert!(is_package_identity("CARGO_MANIFEST_DIR"));
        assert!(is_package_identity("CARGO_BIN_NAME"));
        assert!(is_package_identity("CARGO_CRATE_NAME"));
        assert!(is_package_identity("CARGO_PRIMARY_PACKAGE"));
        assert!(!is_package_identity("CARGO"));
        assert!(!is_package_identity("CARGO_TARGET_DIR"));
        assert!(!is_package_identity("CARGO_HOME"));
    }
}
