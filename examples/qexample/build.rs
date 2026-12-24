//! Generate the linker script for a user program.

fn main() {
    moalinker_std::genlinker().unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
