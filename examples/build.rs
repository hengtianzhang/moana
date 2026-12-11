//! 生成示例根任务的链接脚本。

use std::io;

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=../build.rs");
    moalinker_std::genlinker()
}
