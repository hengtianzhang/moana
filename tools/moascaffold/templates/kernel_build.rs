//! 生成内核链接脚本。

fn main() {
    moalinker::genlinker().unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
