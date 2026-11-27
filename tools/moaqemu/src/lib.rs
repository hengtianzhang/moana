//! `QEMU` `virt` 的宿主运行配置。
//!
//! [`Qemu::for_target`] 通过 [`moatargets::TargetId`] 查找目标的运行配置。
//! `virt` 支持一个核心组，`-cpu` 取自 [`moatargets::CoreGroup::model`]。
//! 运行 CPU 数上限受目标处理器数约束，GICv2 最多支持 8 个 CPU。
//!
//! CPU 和内存范围包含端点，合法值为 `min + n * step`。
//! [`Qemu::args`] 接受整数内存值和可选的 `K`/`M`/`G`/`T` 后缀，
//! 采用二进制单位，无后缀时按 MiB 解释。
//! `-smp` 输出固定的插槽、簇及线程拓扑，`maxcpus` 等于本次运行的 CPU 数。
//!
//! [`Qemu::minimum_version`] 是支持基线，机器版本由 [`Qemu::machine`] 固定。
//! `secure` 和 `virtualization` 控制扩展是否可用，固件与加载方式决定实际入口。
//! `-kernel` 直接加载无 Image 头的加载器裸镜像，
//! 物理入口为 [`Qemu::KERNEL_LOAD_ADDRESS`]。内核 ELF 由加载器装载。

mod config;
mod error;
mod profiles;

pub use config::{Qemu, QemuTopology, Range, Switch};
pub use error::QemuError;
