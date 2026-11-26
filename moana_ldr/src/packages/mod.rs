//! 加载器镜像中的启动包及其装载约定。
//!
//! # `kernel.pkg`
//!
//! 内核包是以 `TRAILER!!!` 结束的 CPIO `newc` 归档。
//!
//! - `elf/<name>` 是保存内核或首个用户任务 ELF 的普通文件。
//! - `kernel/cpuN` 绑定本核的内核映像，由构建侧按本核的 `core_group` 生成。
//! - `root_task/cpuN` 绑定本核的首个用户任务映像，由构建侧按本核的任务配置生成。
//!
//! `N` 是 `CPU_MAP` 的下标，以十进制表示。每个启动核须有且仅有一个内核绑定和一个任务绑定。
//! 两类绑定均为软链接，目标形如 `../elf/kernel-a`，须直接指向包内 `elf/` 下的普通文件。
//! 多个核可链接到同一份 ELF。装载时各核的内核和首个用户任务分别放入本核的私有 RAM。
//! 两类映像均须是静态小端 `AArch64` ELF64 可执行文件。
//! 首个用户任务以 `R|X`、`R`、`R|W` 权限区分代码、只读数据和可写数据段。
//! 每类最多一个装载段，分别映射的段须占用互不相交的页。
//!
//! # `app.pkg`
//!
//! 应用包由用户定义格式，可包含应用、配置和其他数据。
//! 装载约定是将整包原样放入共享 RAM，将基址和长度交给所有内核，
//! 供各自的首个用户任务解释。

mod archive;
mod embed;
mod image;
mod linked;
mod load;
mod memory;

pub(crate) use linked::BootPackages;
pub(crate) use load::KernelLaunch;
