//! Public invocation form of the startup package embedded macro.

#[test]
fn accepts_compile_time_path_expressions() {
    moana_ldr::embed_boot_packages!(
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
    );
}
