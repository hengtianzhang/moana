//! Creation of downstream Cargo commands.

use std::env;
use std::process::Command;

/// Create a command that invokes the current toolchain's Cargo.
///
/// Prefer the environment variable `CARGO` (injected when Cargo is launched), otherwise use the
/// Cargo used to compile this crate. The tool started by `cargo run` inherits environment variables
/// from the upper-level package (e.g., `CARGO_PKG_*`), so we clear them here to prevent downstream
/// builds from failing due to different startup methods.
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

/// Whether Cargo injects identity variables for the "current package".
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
