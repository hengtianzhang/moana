//! 生成示例根任务的链接脚本。

fn main() {
    moalinker_std::genlinker().unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
