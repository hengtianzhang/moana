//! Generate the kernel linker script.

fn main() {
    moalinker::genlinker().unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
