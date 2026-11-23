//! 宿主使用的板级目录、构建策略与约束校验。
//!
//! 每个板型通过 [`BoardSpec`] 定义平台参数、核心组、能力、勘误、编译策略和 QEMU 配置。
//! 目前接入 QEMU virt 的 A53/A72/A76 基础组合，以及只有 1 个核心的 `qemu-virt-cortex-a53-up`。
//! RK3588 实体平台用来校验异构分组和未实现能力的诊断。
//! 生成工程的 xtask 在宿主依赖本库；
//! 内核和用户程序分别依赖 `moana` 和 `moana_std`，不依赖板型目录。
//!
//! # 核心组与异构
//!
//! 板型的核心按 [`CoreGroup`] 分组，同一组的核心型号、参数、能力选择和代码生成策略相同，
//! [`BoardSpec::CPUS`] 逐核记录 MPIDR affinity 和配置组下标。
//! 核心数取自该表，不生成内核容量常量；每个内核实例只管理一个核心。
//!
//! 异构板型按核心类型分为多个核心组，每个核心组对应一份内核镜像；
//! 运行在某个核心上的用户程序按该核心组的策略编译。
//! [`BuildPlan::cores`] 按核心组给出各自的 [`CorePlan`]。
//!
//! # 配置与构建许可
//!
//! [`BoardSpec`] 是密封 trait，外部只能选择已登记板型。型号不自动推导能力、勘误或安全缓解；
//! 一个核心组的最终能力集合为内核和用户目标的 [`Target::requires`]、
//! 板级 [`BoardSpec::ENABLE`] 与该组 [`CoreGroup::enable`] 的并集，不自动补齐依赖。
//! 板级选择放中断控制器、平台勘误等全板共用的条目，核心级选择放 CPU 能力、
//! CPU 勘误和缓解。
//!
//! [`BoardId::build_plan`] 逐个核心组校验依赖、互斥和实现状态，
//! 工具通过返回的 [`BuildPlan`] 生成运行库配置 trait 的常量和目标编译选项。
//! [`CorePlan::constants`] 给出该核心组 `impl Config` 应写出的全部常量：
//! ASID 位宽、DMA 对齐等数值参数，以及每项已实现能力的 `bool` 常量，未选择的取 `false`。
//! 配置 trait 不提供默认值，生成结果与 trait 声明不一致时在编译期报错。
//! FP/ASIMD 已由用户 ABI 固定要求，不设置可关闭的常量。
//! 配置常量选择支持代码，目标指令扩展由 [`CorePlan::rustflags`] 单独启用。
//! 运行库只声明通用常量，不声明板型标识。
//! 能力定义中的 [`Implementation::constant`] 必须对应真实实现，
//! 不能在配置 trait 中增加空常量绕过 [`Status::Unimplemented`]。
//!
//! [`BoardInfo::validate`] 允许校验草案结构；构建计划固定采用普通页表描述符、
//! 4 KiB 基础页和 48 位 VA。合法但尚未实现的页表参数返回 [`ConfigError::UnimplementedParameter`]；
//! 未实现的能力和勘误也不能进入构建计划。
//! 页表位宽和粒度必须与分配器、ELF 及用户 ABI 一致，修改常量不能代替对应实现。
//! 修改板型参数后，须重新生成工程，使配置常量与板型定义保持一致。
//!
//! # 目标 ABI 与代码生成
//!
//! 板型复用 [`AARCH64`] 的公共构建设置，数值参数由各自的 [`BoardSpec`] 定义。
//! `cargo-moana` 将其写入生成工程；[`Profile`] 使用 Cargo 字段名，
//! `trim-paths` 需要相应 nightly 功能。
//! 构建入口按内核和用户侧显式传入 `--target`，宿主工具不继承目标选项。
//!
//! 用户目标 `aarch64-unknown-none` 默认启用 `+v8a,+strict-align,+neon`，
//! 使用 FP/SIMD 寄存器传参。FP/ASIMD 是 ABI 基础要求，不能通过 `-neon` 改成 softfloat ABI。
//! 内核目标 `aarch64-unknown-none-softfloat` 默认使用 `+v8a,+strict-align,-neon` 和 softfloat ABI，
//! 无需额外追加 softfloat 开关；这不表示硬件没有 FP/SIMD。
//! 与用户目标组合时，内核仍须提供硬件检测、用户访问授权和任务状态管理，
//! 状态存取由受控汇编完成。用户侧 `+neon`、`+aes`、`+sve` 等指令参数不能传入普通内核构建。
//!
//! `v8a` 表示基础 Armv8-A；`strict-align` 约束编译器访存，
//! 不代替页表内存属性、MMIO 访问宽度或 `SCTLR_EL1` 对齐检查策略。
//! CRC、LSE 等通用寄存器扩展与 softfloat 不冲突，但仍须按目录选择并核验硬件。
//! CRC、LSE、AES、FP16、SVE、SME 等扩展不由用户目标默认启用；
//! 目标提供 128 位原子操作也不意味着硬件必须具备 LSE/LSE128，基础实现可使用独占访问。
//!
//! 当前内置板型仅选择 CRC/LSE 策略。扩展代码生成策略时，必须核验 LLVM 隐含扩展、
//! 函数级 `target_feature`、手写汇编及预编译代码，不能只检查 flags 字符串。
//! 勘误要求的 [`Implementation::target_features`]、
//! [`Implementation::linker_fixes`] 不能被其他策略覆盖；
//! 冲突须拒绝，不能由参数顺序决定。
//!
//! # 启动与 QEMU
//!
//! 生成工程用 `objcopy` 生成无 Image 头的裸镜像，由 QEMU `-kernel` 直接加载，
//! 首条指令为物理入口。
//! [`BoardSpec::KERNEL_LOAD_ADDRESS`] 由生成器传给 `moalinker::MkLinker::set_start_offset`，
//! 链接虚拟地址为内核基址加该物理地址。
//! 该字段不产生 QEMU 地址参数；当前 virt 要求加载地址为 RAM 起点加 `0x80000`。
//! 链接后须核验镜像加载范围位于 RAM 内，且不与 DTB/initrd 等启动数据重叠。
//!
//! boot 阶段信任板型配置，配置错误应修正板型；进入 Rust 初始化后再核验硬件，
//! 该核验不保护已违反板型契约的 boot 阶段。ASID 配置位宽可小于硬件上限，
//! 但组内每个核心均须满足。构建参数不能代替硬件检查，
//! QEMU 配置也不能证明内核已经支持相应入口 EL 或设备。
//!
//! 实体板的 [`BoardSpec::QEMU`] 为 `None`。QEMU virt 只能指定一种 `-cpu`，
//! 因此 QEMU 板型必须恰好有一个核心组，`-cpu` 取自该组的 [`CoreGroup::model`]，
//! 运行 CPU 数上限不得超过板型声明的处理器数。
//! [`BuildPlan::qemu_args`] 根据板型生成 QEMU 参数并校验 CPU 拓扑、数量及步长。
//! 内存参数接受整数及可选的 `K`/`M`/`G`/`T` 后缀，按二进制单位解析，不区分大小写；
//! 无后缀按 MiB 解释，与 QEMU 一致。例如 `2048`、`2048M` 和 `2G` 均生成 `-m 2048M`。
//! CPU 和内存的范围为闭区间，合法值为 `min + n * step`；
//! 生成工程省略运行配置时使用板型默认值，QEMU 固定项不可由运行参数覆盖。
//! `GICv2` 的 CPU 上限不得超过 8。拓扑固定插槽数、每插槽簇数和每核线程数，
//! 每簇核心数为 `cpus / (sockets * clusters * threads)`，范围和步长须保证结果为正整数。
//! 输出完整 `-smp` 拓扑，`maxcpus` 等于实际 CPU 数，不预留热插拔 CPU。
//!
//! `secure` 和 `virtualization` 暴露 EL3/EL2；实际入口还取决于固件与加载方式。
//! [`Qemu::minimum_version`] 是支持基线，机器版本由 [`Qemu::machine`] 固定，
//! 不能解释为 CPU 首次引入的版本。板型配置按 QEMU 10.2.1 核对，
//! 未覆盖全部 CPU/内存组合的运行行为。
//!
//! # DMA 对齐
//!
//! [`Parameters::dma_cache_alignment_bytes`] 是非一致 DMA 隔离粒度的唯一板级配置源。
//! 构建计划将其转换为内核配置常量 `DMA_CACHE_ALIGNMENT`，与 ASID 位宽使用同一机制。
//! 支持 4 至 4096 字节的二次幂；未声明时常量为 `0`。该参数不经过构建脚本，
//! 也不向用户态配置添加常量；用户态通过系统查询取得内核核验后的值。
//! 启动后仍须逐核核验，但 CPU 寄存器核验不能替代平台保证：
//! 平台声明须覆盖设备路径上的缓存行、写回粒度及勘误要求。
//! 当前逐页维护只支持不超过 4096 字节基础页的粒度，超出范围的板型参数在构建计划校验时拒绝。
//!
//! # 目录维护参考
//!
//! [Linux v7.0](https://github.com/torvalds/linux/tree/v7.0) 用于查漏与核对，
//! 不决定 Moana 的策略。以下路径均相对该版本源码根目录：
//!
//! - `arch/arm64/tools/sysreg` 核对寄存器编码；
//!   `arch/arm64/include/uapi/asm/hwcap.h`、
//!   `Documentation/arch/arm64/elf_hwcaps.rst` 核对用户语义；`arch/arm64/kernel/cpufeature.c`、
//!   `cpu_errata.c` 和 `arch/arm64/Kconfig` 核对检测、修订例外与配置。
//! - `Documentation/arch/arm64/` 下的 `sve.rst`、`sme.rst`、`pointer-authentication.rst`、
//!   `memory-tagging-extension.rst`、`gcs.rst` 说明状态和用户约定；
//!   `arch/arm64/kernel/fpsimd.c`、`arch/arm64/include/asm/fpsimd.h` 核对状态管理，
//!   `arch/arm64/include/uapi/asm/sve_context.h`、
//!   `sigcontext.h` 核对寄存器布局和 `ZA_SIG_REGS_SIZE`。
//!   信号 ABI 的 `__SVE_VQ_MAX` 预留未来扩展，不能作为当前硬件长度上限。
//! - `Documentation/arch/arm64/silicon-errata.rst`、`arch/arm64/kernel/cpu_errata.c`、
//!   `entry-common.c`、`traps.c` 核对 CPU 匹配、异常与 RAS 规避；
//!   `drivers/clocksource/arm_arch_timer.c`、`drivers/irqchip/irq-gic-v3.c`、
//!   `irq-gic-v3-its.c` 核对计数器和 GIC/ITS；
//!   `drivers/iommu/arm/` 下的 `arm-smmu/arm-smmu-impl.c`、
//!   `arm-smmu-v3/arm-smmu-v3.c` 及 `drivers/perf/arm_smmuv3_pmu.c` 核对 SMMU、
//!   PMCG 计数与停用约束。
//! - `arch/arm64/kernel/proton-pack.c`、`entry.S`、`entry-common.c` 核对 Spectre 与固件接口；
//!   `arch/arm64/include/asm/assembler.h`、`barrier.h`、
//!   `arch/arm64/mm/context.c` 核对 BHB、屏障与地址空间切换；
//!   `arch/arm64/include/asm/cputype.h`、`cache.h`、
//!   `arch/arm64/mm/dma-mapping.c` 核对 CPU 身份、缓存粒度与非一致 DMA。
//! - `Documentation/devicetree/bindings/timer/arm,arch_timer.yaml` 核对计数器频率属性；
//!   `Documentation/devicetree/bindings/arm/psci.yaml`、
//!   `drivers/firmware/psci/psci.c` 核对 PSCI 通道与版本语义。
//!
//! [LLVM llvmorg-22.1.4](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4) 中，
//! `llvm/lib/Target/AArch64/AArch64Features.td` 核对 SVE 到 FullFP16、SVESHA3 到 SHA3 等依赖，
//! `AArch64SVEInstrInfo.td` 核对 SVE 与 I8MM/BF16 的组合条件，
//! `AArch64SLSHardening.cpp` 核对 SLS 指令覆盖、跳板和屏障生成。
//! 上游源码不一定包含 rustc 的全部补丁；最终硬件语义仍须对照 Arm DDI 0487 与芯片手册。

mod board;
mod boards;
mod build;
mod capabilities;
mod catalog;
mod codegen;
mod parameters;
mod plan;
mod qemu;
mod validation;
pub use board::{BoardId, BoardInfo, BoardSpec, CoreGroup, Cpu};
pub use boards::{
    QemuVirtCortexA53, QemuVirtCortexA53Up, QemuVirtCortexA72, QemuVirtCortexA76, Rk3588,
};
pub use build::{AARCH64, Build, Profile, Scope, Target};
pub use capabilities::{Capability, CapabilityDef, Implementation, Status};
pub use codegen::{Codegen, CodegenDef, ConditionalRequirement};
pub use parameters::{
    CoreParameters, Parameter, ParameterRule, ParameterValue, Parameters, PsciConduit,
    TranslationMode,
};
pub use plan::{BuildPlan, ConstItem, ConstValue, CorePlan, LoaderPlan, LoaderRequirements};
pub use qemu::{Qemu, QemuTopology, Range, Switch};
pub use validation::ConfigError;
