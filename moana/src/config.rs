//! 内核镜像的编译期配置。

/// 一份内核镜像的编译期配置，由生成工程按核心组实现。
///
/// 各常量的值由板型目录（`moaboards`）的构建计划给出，由生成工程写入 `impl Config for Board`。
/// 本 trait 不提供默认值：生成结果缺少或多出常量时在编译期报错。
/// 能力常量只为已实现的能力声明，取 `true` 表示该核心组选择了对应能力；
/// 启动后仍须核验硬件，违约时打印并 panic。
pub trait Config {
    /// `ASID` 的配置位宽，可小于硬件上限，组内每个核心均须满足。
    const ASID_BITS: u8;

    /// 额外的 `DMA` 缓存隔离对齐，单位为字节；`0` 表示无需额外对齐。
    const DMA_CACHE_ALIGNMENT: usize;

    /// 无需等待探测即可使用 `LSE` 原子指令。
    const ATOMICS: bool;

    /// 使用有效 `IDC` 完成可执行同步；启动时核验 `CTR`/`CLIDR`，不影响 `DMA` 维护。
    const CACHE_IDC: bool;

    /// 无需等待探测即可使用 `CRC32` 指令。
    const CRC32: bool;

    /// 平台提供 `GICv3` 系统寄存器接口。
    const GICV3: bool;
}
