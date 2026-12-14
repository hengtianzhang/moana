//! 启动包嵌入宏的公开调用形式。

#[test]
fn accepts_compile_time_path_expressions() {
    moana_ldr::embed_boot_packages!(
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
    );
}
