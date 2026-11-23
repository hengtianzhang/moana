//! `CPU` 能力、勘误和缓解目录；说明保留在源码注释中。

use crate::Parameter;
use crate::catalog::catalog;

/// 实现状态，不代表硬件是否支持。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// 已完成实现及相应验证。
    Implemented,
    /// 尚未完成实现，不能进入可执行构建计划。
    Unimplemented,
}

/// 某一侧的实现和强制修复约束。
#[derive(Clone, Copy, Debug)]
pub struct Implementation {
    /// 对应 `moana` 或 `moana_std` 配置 trait 中的 `bool` 关联常量名；未实现条目尚不可启用。
    pub constant: Option<&'static str>,
    /// 必须满足的指令集开关，不能由后续参数覆盖。
    pub target_features: &'static [&'static str],
    /// 最终 `ELF` 必须应用的链接修复。
    pub linker_fixes: &'static [&'static str],
}

impl Implementation {
    /// 没有配置常量、指令集开关和链接修复的一侧。
    pub const NONE: Self = Self { constant: None, target_features: &[], linker_fixes: &[] };

    /// 只声明配置常量名的一侧。
    pub const fn constant(name: &'static str) -> Self {
        Self { constant: Some(name), ..Self::NONE }
    }
}

/// 能力、勘误或安全缓解的依赖信息。
#[derive(Clone, Copy, Debug)]
pub struct CapabilityDef {
    /// 稳定的目录标识。
    pub id: &'static str,
    /// 实现状态。
    pub status: Status,
    /// 用户态能力通告标识，不是硬件使能开关。
    pub hwcap: Option<&'static str>,
    /// 必须已选择的前提，不自动增加。
    pub requires: &'static [Capability],
    /// 不可同时选择的条目。
    pub conflicts: &'static [Capability],
    /// 必须提供的参数。
    pub parameters: &'static [Parameter],
    /// 参数契约尚未确定，必须拒绝构建。
    pub parameters_pending: bool,
    /// 内核责任。
    pub kernel: Implementation,
    /// 用户态责任。
    pub user: Implementation,
}

catalog! {
/// 已登记的能力、勘误和缓解，登记不代表已实现。
pub enum Capability;

/// 条目的约束及实现契约。
fn definition -> CapabilityDef;

/// `AArch64` 用户态基础标量浮点能力，包括单精度、双精度运算及 `FPCR`/`FPSR`；
/// 半精度和向量扩展单独定义。
//
// hwcap：
// HWCAP_FP
//
// hardware：
// 所有可运行该用户任务的 CPU 均须支持基础浮点。
// 检查 ID_AA64PFR0_EL1.FP：0b0000 支持基础浮点，0b0001 还支持半精度，0b1111 表示未实现；
// 其他编码需核验。
// 固件须允许内核管理浮点访问；CPU 具备执行单元不代表用户态已获访问权限。
//
//
// compiler：
// 用户目标 aarch64-unknown-none 已包含基础 FP/NEON 能力及相应调用约定，
// 本项无需额外追加 target-feature。
// 内核目标 aarch64-unknown-none-softfloat 使用 softfloat ABI，普通内核代码不依赖 FP/SIMD；
// 状态存取由专用汇编完成。
// 当前工具链的 fp-armv8 仅列在 LLVM 特性中，不作为已确认的 rustc target-feature 输出。
//
//
// kernel：
// 用户 ABI 固定要求基础 FP/ASIMD；内核无条件提供逐核 Rust 初始化检查及共用 FPSIMD 状态管理。
// 配置用户态浮点访问权限，初始化任务的浮点状态，保存和恢复 V0–V31、FPCR、FPSR。
// 浮点与 SIMD 共用寄存器状态管理；保证任务切换、抢占及跨核迁移时状态不丢失、不串扰。
// 可主动保存恢复，也可使用惰性陷入；惰性方案需计入重新启用浮点时的异常处理开销。
// 状态存储提前准备，切换路径不分配；支持代码、访问授权和状态管理均由内核提供。
//
//
// user：
// 程序及其依赖采用匹配的目标和浮点 ABI，可通过 f32/f64 等运算使用基础浮点。
// 无需自行开启硬件，也不负责操作系统任务切换时的浮点状态保存恢复。
// 当前用户目标已要求基础 FP，不能仅通过 board 禁用 FP 后继续使用该目标。
Fp => CapabilityDef { id: "features.fp", status: Status::Implemented,
 hwcap: Some("HWCAP_FP"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// `AArch64` 用户态 `Advanced` `SIMD`（`NEON`）能力，
/// 使用 `V0`–`V31` 进行固定宽度的整数和浮点向量运算；`FP16`、`BF16`、点积及 `SVE` 等扩展单独定义。
//
// hwcap：
// HWCAP_ASIMD
//
// hardware：
// 所有可运行该用户任务的 CPU 均须支持基础 Advanced SIMD。
// 检查 ID_AA64PFR0_EL1.AdvSIMD：0b0000 支持基础 SIMD，0b0001 还支持半精度浮点，0b1111 表示未实现；
// 其他编码需核验。
// 固件须允许内核管理 FP/SIMD 访问；编译器允许生成 NEON 指令不代表硬件具备能力或用户态已获访问权限。
//
//
// compiler：
// 全局代码生成另选 codegen.neon；仅选择本能力不输出 target-features。
// 用户目标默认已有 NEON，目标基础要求仍不可禁用；普通内核保持 softfloat，状态存取用专用汇编。
//
//
// kernel：
// 基础 ASIMD 与 FP 一起由用户 ABI 固定要求，内核共用状态管理，不提供可关闭的配置常量。
// 配置用户态 FP/SIMD 访问权限，初始化并保存和恢复完整的 V0–V31、FPCR、FPSR。
// 与 features.fp 共用同一套 FPSIMD 状态管理，不为 SIMD 再维护一份独立寄存器存档。
// 保证任务切换、抢占及跨核迁移时状态不丢失、不串扰；若使用惰性陷入，
// 需计入重新启用时的异常处理开销。
// 状态存储提前准备，切换路径不分配；普通内核保持 softfloat，不允许自动使用 NEON。
//
//
// user：
// 允许编译器生成基础 NEON 指令，可使用自动向量化、相应 intrinsic 或汇编；
// 并不保证每段代码都会向量化。
// 程序及其依赖遵守匹配的目标和 ABI，无需自行开启硬件，也不负责操作系统任务切换时的寄存器保存恢复。
// 当前用户目标已要求基础 ASIMD，不能仅通过 board 禁用它后继续使用该目标；
// 额外指令扩展仍需分别满足条件。
Asimd => CapabilityDef { id: "features.asimd", status: Status::Implemented,
 hwcap: Some("HWCAP_ASIMD"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 通用计时器事件流：周期性产生可使 `WFE` 等待退出的事件；事件本身不投递定时器中断，
/// 也不等同于调度器唤醒任务。
//
// hwcap：
// HWCAP_EVTSTRM
//
// hardware：
// 所有可运行相关用户任务的 CPU 均须具备可用的通用计时器事件生成功能，
// 计数器频率须与平台实际配置一致。
// 固件须允许内核配置 CNTKCTL_EL1，并允许用户 WFE 按预期执行；不能仅凭 CPU 型号认定事件流已可用。
// 事件流由计数器指定位的跳变产生，频率受计数器频率和可选分频限制；
// 使用 EVNTIS 扩展选择范围时还须核验 ECV 支持。
//
//
// compiler：
// 事件流是计时器运行配置，不是新增指令集；内核和用户侧均无需本项专用的 target-feature。
// WFE 属于基础 AArch64 指令，可通过汇编或对应封装使用；只有执行 WFE 并不会自动配置周期性事件流。
// WFET/WFIT 对应独立的 WFxT 扩展，不作为本项的编译参数或必需依赖。
//
//
// kernel：
// 在每个 CPU 启动时核验计时器频率和访问条件，配置 CNTKCTL_EL1 的 EVNTI、EVNTDIR、EVNTEN，
// 按硬件能力处理 EVNTIS。
// 本项沿用 HWCAP_EVTSTRM 的含义：按实际计数器频率选择分频，形成约 10 kHz 的事件流；
// 只启用任意频率事件不等于满足该通告。
// 允许 EL0 使用 WFE，保留计时器和计数器的其他访问控制；
// CPU 上线或从丢失寄存器状态的休眠中恢复时重新建立配置。
// 通告能力前须确保相关 CPU 配置一致并验证事件等待行为；不需要每任务的事件流寄存器存档。
// 周期性事件可减少 WFE 等待时间，也会增加等待循环重试及功耗；频率选择须评估这两方面的成本。
//
//
// user：
// 可在等待循环中使用 WFE，由事件流提供周期性的再次检查机会；无需自行配置计时器或开启硬件功能。
// WFE 可能提前返回或被其他事件唤醒，每次返回后仍须重新检查等待条件，并使用正确的原子操作和内存序。
// 事件周期不提供精确超时或硬实时保证；不依赖该事件流的等待方式无需启用本项。
Evtstrm => CapabilityDef { id: "features.evtstrm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_EVTSTRM"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("EVTSTRM"), user: Implementation::NONE },
/// `AArch64` 用户态 `AES` 指令能力，提供 `AESE`、`AESD`、`AESMC`、`AESIMC` 等轮运算；
/// 完整加解密算法由软件组织，`PMULL` 能力单独定义。
//
// hwcap：
// HWCAP_AES
//
// hardware：
// 所有可运行该用户任务的 CPU 均须支持所使用的 AES 指令。
// 检查 ID_AA64ISAR0_EL1.AES：0b0000 表示未实现，0b0001 支持 AES，0b0010 还支持 PMULL；
// 其他编码需核验。
// AES 指令使用 SIMD 寄存器，需要基础 SIMD 能力和有效的 FP/SIMD 访问权限；
// HWCAP_AES 本身不承诺 PMULL。
// 仅当另选 codegen.aes 时，编译策略才要求同时具备 PMULL。
//
//
// compiler：
// 全局代码生成另选 codegen.aes；仅选择本能力不输出 target-features。
// codegen.aes 的开关覆盖 AES 与 PMULL，故编译策略要求两项能力；这不改变两项 HWCAP 的独立含义。
// 受控汇编只能使用已选能力的指令，须限制函数/汇编文件的 ISA；
// 仅设置能力 cfg 不会使编译器认识新指令。
//
//
// kernel：
// aarch64_fpsimd_aes 选择 AES 的逐核启动检查及用户可用能力处理；硬件检测和判断逻辑实现在内核中。
// aarch64_fpsimd 负责基础 FP 检查、访问授权及共用状态管理；ASIMD 由 aarch64_fpsimd_asimd 检查，
// 要求的能力缺失时停止启动。
// 沿用 FP/ASIMD 的 V0–V31、FPCR、FPSR 状态管理，保证任务切换、抢占及跨核迁移时状态隔离。
// AES 没有独立的任务寄存器存档，也无需单独的 AES 使能寄存器；不向普通 softfloat 内核代码追加 +aes。
// 状态存储提前准备，切换路径不分配；采用惰性 FPSIMD 管理时，首次使用路径的异常处理开销仍需计入。
//
//
// user：
// 通过密码库、AES intrinsic 或汇编组织轮运算、密钥扩展和工作模式；
// 开启指令特性不会自动把普通软件算法替换成硬件 AES。
// 无需自行配置特权寄存器；依赖内核完成访问授权和寄存器状态管理。
// 本配置采用静态选择，运行前必须满足 AES 和 PMULL 条件；
// 只有 AES 而没有 PMULL 的 CPU 不能使用此全局 +aes 配置。
// 算法实现仍须用已知答案测试核验正确性，并评估具体负载的吞吐和延迟；
// 硬件指令支持不等于完整算法已正确实现。
Aes => CapabilityDef { id: "features.aes", status: Status::Unimplemented,
 hwcap: Some("HWCAP_AES"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_AES"), user: Implementation::constant("FPSIMD_AES") },
/// `AArch64` 用户态 64 位多项式无进位长乘法，提供 `PMULL`/`PMULL2` 的 64×64→128 位运算，
/// 常用于 `GCM` 的 `GHASH` 等算法；不等同于普通整数乘法或 `AES` 轮运算。
//
// hwcap：
// HWCAP_PMULL
//
// hardware：
// 所有可运行该用户任务的 CPU 均须支持 PMULL/PMULL2 的 64 位多项式操作数形式。
// 检查 ID_AA64ISAR0_EL1.AES：0b0010 表示支持 AES 和 PMULL，0b0001 只有 AES，0b0000 两者均未实现；
// 其他编码需核验。
// 基础 NEON 的 8 位多项式乘法不能证明本项的 64 位形式可用；本项使用 SIMD 寄存器，
// 需满足 FP/SIMD 访问条件。
// HWCAP_PMULL 与 HWCAP_AES 分别描述多项式乘法和 AES 指令能力，编译器共用开关不改变这一区别。
//
//
// compiler：
// 全局代码生成另选 codegen.aes；仅选择本能力不输出 target-features。
// codegen.aes 的开关覆盖 AES 与 PMULL，故编译策略要求两项能力；这不改变两项 HWCAP 的独立含义。
// 受控汇编只能使用已选能力的指令，须限制函数/汇编文件的 ISA；
// 仅设置能力 cfg 不会使编译器认识新指令。
//
//
// kernel：
// aarch64_fpsimd_pmull 选择 PMULL 的逐核启动检查及用户可用能力处理；
// 硬件检测和判断逻辑实现在内核中。
// aarch64_fpsimd 负责基础 FP 检查、访问授权及共用状态管理；ASIMD 由 aarch64_fpsimd_asimd 检查，
// 要求的能力缺失时停止启动。
// 沿用 FP/ASIMD 的 V0–V31、FPCR、FPSR 状态管理，保证任务切换、抢占及跨核迁移时状态隔离。
// PMULL 没有独立的任务寄存器存档，也无需单独的 PMULL 使能寄存器；
// 不向普通 softfloat 内核代码追加 +aes。
// 状态存储提前准备，切换路径不分配；采用惰性 FPSIMD 管理时，首次使用路径的异常处理开销仍需计入。
//
//
// user：
// 通过密码库、多项式乘法 intrinsic 或汇编使用 PMULL/PMULL2；
// 完整的 GHASH 等算法还需软件组织分块运算与多项式约简。
// 普通整数乘法不是无进位乘法；开启该编译特性不会自动把任意软件算法替换成 PMULL，
// 也不会自动完成 AES 加解密。
// 无需自行配置特权寄存器；本配置采用静态选择，运行前必须满足 AES、PMULL 和内核 FPSIMD 支持条件。
// 算法实现须用已知答案测试核验正确性，并测量具体负载的吞吐和延迟；指令可用不代表完整算法已验证。
Pmull => CapabilityDef { id: "features.pmull", status: Status::Unimplemented,
 hwcap: Some("HWCAP_PMULL"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_PMULL"), user: Implementation::constant("FPSIMD_PMULL") },
/// `SHA`-1 指令
//
// hwcap：
// HWCAP_SHA1
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.SHA1 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.sha2；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 SHA1C/SHA1P/SHA1M、SHA1H 及消息扩展指令实现 SHA-1 压缩轮；填充、
// 分块和完整摘要流程仍由软件完成。
Sha1 => CapabilityDef { id: "features.sha1", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SHA1"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SHA1"), user: Implementation::constant("FPSIMD_SHA1") },
/// `SHA`-256 指令
//
// hwcap：
// HWCAP_SHA2
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.SHA2 为 0b0001/0b0010；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.sha2；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 SHA256H/SHA256H2、SHA256SU0/SHA256SU1 实现 SHA-256 压缩及消息扩展；
// 输入分块与完整摘要流程仍由软件完成。
Sha2 => CapabilityDef { id: "features.sha2", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SHA2"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SHA2"), user: Implementation::constant("FPSIMD_SHA2") },
/// `CRC32`/`CRC32C`
//
// hwcap：
// HWCAP_CRC32
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.CRC32 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.crc；仅选择本能力不输出 target-features。
//
//
// kernel：
// 无需新增任务状态；启动时核验 CRC32 字段后才能进入按 +crc 编译的路径。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 CRC32/CRC32C 的字节、半字、字和双字更新指令；初值、最终异或和分块规则由协议实现决定。
Crc32 => CapabilityDef { id: "features.crc32", status: Status::Implemented,
 hwcap: Some("HWCAP_CRC32"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CRC32"), user: Implementation::NONE },
/// `LSE` 原子指令
//
// hwcap：
// HWCAP_ATOMICS
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.Atomic 为 0b0010/0b0011；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.lse；仅选择本能力不输出 target-features。
//
//
// kernel：
// 无需新增任务寄存器；在运行可能包含 LSE 的原子代码前核验硬件，并审查共享内存类型、对齐及原子宽度。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过原子 API 或经验证的 LSE 汇编实现同步，正确选择 acquire/release 等内存序；LSE 不替代锁协议，
// 也不保证无争用。
Atomics => CapabilityDef { id: "features.atomics", status: Status::Implemented,
 hwcap: Some("HWCAP_ATOMICS"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ATOMICS"), user: Implementation::NONE },
/// 标量半精度浮点
//
// hwcap：
// HWCAP_FPHP
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.FP 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.fp16；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用标量半精度浮点运算；核对舍入、非正规数和异常行为，不能把基础 FP 支持当成 FP16 运算支持。
Fphp => CapabilityDef { id: "features.fphp", status: Status::Unimplemented,
 hwcap: Some("HWCAP_FPHP"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FPHP"), user: Implementation::constant("FPSIMD_FPHP") },
/// `SIMD` 半精度浮点
//
// hwcap：
// HWCAP_ASIMDHP
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.AdvSIMD 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.fp16；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用半精度浮点向量运算；每个 lane 的精度、舍入及异常行为遵循 FP16 指令定义。
Asimdhp => CapabilityDef { id: "features.asimdhp", status: Status::Unimplemented,
 hwcap: Some("HWCAP_ASIMDHP"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_ASIMDHP"), user: Implementation::constant("FPSIMD_ASIMDHP") },
/// `SIMD` 舍入倍乘累加
//
// hwcap：
// HWCAP_ASIMDRDM
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.RDM 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.rdm；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SQRDMLAH/SQRDMLSH 等舍入、饱和倍乘累加指令；检查定点数缩放、饱和边界和 FPSR.QC 状态。
Asimdrdm => CapabilityDef { id: "features.asimdrdm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_ASIMDRDM"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_ASIMDRDM"), user: Implementation::constant("FPSIMD_ASIMDRDM") },
/// `JavaScript` 语义浮点到整数转换
//
// hwcap：
// HWCAP_JSCVT
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.JSCVT 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.jsconv；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过 FJCVTZS 实现规定的浮点到整数转换语义；它用于特定 JavaScript 数值转换规则，
// 不替代所有普通浮点转换。
Jscvt => CapabilityDef { id: "features.jscvt", status: Status::Unimplemented,
 hwcap: Some("HWCAP_JSCVT"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_JSCVT"), user: Implementation::constant("FPSIMD_JSCVT") },
/// 复数浮点运算
//
// hwcap：
// HWCAP_FCMA
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.FCMA 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.fcma；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 FCMLA/FCADD 等指令实现复数乘加和加法；软件明确实部、虚部排列和旋转参数。
Fcma => CapabilityDef { id: "features.fcma", status: Status::Unimplemented,
 hwcap: Some("HWCAP_FCMA"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FCMA"), user: Implementation::constant("FPSIMD_FCMA") },
/// `RCpc` `acquire` `load`
//
// hwcap：
// HWCAP_LRCPC
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.LRCPC 为 0b0001/0b0010/0b0011；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.rcpc；仅选择本能力不输出 target-features。
//
//
// kernel：
// 核验 RCpc 等级，审查采用 LDAPR 的 acquire 路径与内存模型；无专属上下文状态。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 RCpc acquire load 时遵守其传播与排序语义；不能把任意 RCsc 序列机械替换为更弱的序列。
Lrcpc => CapabilityDef { id: "features.lrcpc", status: Status::Unimplemented,
 hwcap: Some("HWCAP_LRCPC"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LRCPC"), user: Implementation::constant("LRCPC") },
/// 清缓存至持久化点 `PoP`
//
// hwcap：
// HWCAP_DCPOP
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.DPB 为 0b0001/0b0010；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.dpb；仅选择本能力不输出 target-features。
//
//
// kernel：
// 核验硬件和平台持久化域，按访问策略配置用户 DC CVAP 权限及陷入处理；
// 维护范围与完成屏障由内核或持久化接口定义。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 对允许的地址执行 DC CVAP 并配合规定的完成屏障；清到 PoP 是否断电保持由平台决定，
// 不可用来替代 DMA 同步。
Dcpop => CapabilityDef { id: "features.dcpop", status: Status::Unimplemented,
 hwcap: Some("HWCAP_DCPOP"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DCPOP"), user: Implementation::constant("DCPOP") },
/// `SHA`-3 指令
//
// hwcap：
// HWCAP_SHA3
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.SHA3 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.sha3；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 EOR3、RAX1、XAR、BCAX 等指令构造 SHA-3/Keccak 运算；轮常量、状态排列与填充规则由算法实现负责。
Sha3 => CapabilityDef { id: "features.sha3", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SHA3"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SHA3"), user: Implementation::constant("FPSIMD_SHA3") },
/// `SM3` 哈希指令
//
// hwcap：
// HWCAP_SM3
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.SM3 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.sm4；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 SM3 专用轮运算和消息扩展指令组织 SM3 摘要计算；完整分组处理和填充规则仍由软件实现。
Sm3 => CapabilityDef { id: "features.sm3", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SM3"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SM3"), user: Implementation::constant("FPSIMD_SM3") },
/// `SM4` 分组密码指令
//
// hwcap：
// HWCAP_SM4
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.SM4 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.sm4；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 SM4E、SM4EKEY 组织 SM4 轮运算与密钥扩展；工作模式及缓冲区处理仍由密码库负责。
Sm4 => CapabilityDef { id: "features.sm4", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SM4"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SM4"), user: Implementation::constant("FPSIMD_SM4") },
/// 整数点积
//
// hwcap：
// HWCAP_ASIMDDP
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.DP 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.dotprod；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 SDOT/UDOT 对字节元素作点积并累加到较宽整数元素；核对有符号性、累加宽度和溢出语义。
Asimddp => CapabilityDef { id: "features.asimddp", status: Status::Unimplemented,
 hwcap: Some("HWCAP_ASIMDDP"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_ASIMDDP"), user: Implementation::constant("FPSIMD_ASIMDDP") },
/// `SHA`-512 指令
//
// hwcap：
// HWCAP_SHA512
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.SHA2 为 0b0010；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.sha3；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 SHA512H/SHA512H2、SHA512SU0/SHA512SU1 实现 SHA-512 压缩及消息扩展；
// 不能只凭支持 SHA-256 判断本项可用。
Sha512 => CapabilityDef { id: "features.sha512", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SHA512"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SHA512"), user: Implementation::constant("FPSIMD_SHA512") },
/// 可伸缩向量基础
//
// hwcap：
// HWCAP_SVE
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001；其他编码须按规范确认。
// 还须检查固件对 EL1/EL0 的访问授权及支持的向量长度；只有 ID 字段不足以运行用户代码。
//
//
// compiler：
// 全局代码生成另选 codegen.sve；仅选择本能力不输出 target-features。
// codegen.sve 负责完整 FP16 的隐含依赖与显式 +fp16；SVE 能力本身不再自动要求 fphp/asimdhp。
// 受控 SVE 汇编必须限制实际使用的指令；只要某个函数或文件使用 +sve 编译，
// 就须满足同样的完整 FP16 约束。
// 用户编译参数不传给普通内核 softfloat 代码；仍须核验向量长度假设、函数 ABI 和 intrinsic/汇编。
//
//
// kernel：
// 检查每个 CPU 的 SVE 与可用 VL，配置 CPACR_EL1.ZEN、ZCR_EL1；为任务保存 Z0–Z31、P0–P15、FFR、
// FPCR/FPSR 及 VL 控制。
// V 寄存器与 Z 低位重叠，须保持唯一一致状态。
// 板级必须给出 sve-vl-bits；配置 ZCR_EL1 后逐核核验实际 VL 等于所选值，不接受静默缩短。
// 按固定 VL 预留上下文，切换路径不临时分配；与 SME 共用的向量保存区须覆盖两种模式所需长度。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按实际 VL 编写谓词化向量循环，处理尾部元素和 first-fault 读取；跨函数调用遵守所选 SVE ABI，
// 不能假定 VL 恒为 128 位。
Sve => CapabilityDef { id: "features.sve", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SVE"), requires: &[Capability::Fp], conflicts: &[], parameters: &[Parameter::SveVlBits], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE"), user: Implementation::constant("FPSIMD_SVE") },
/// 半精度乘、单精度累加
//
// hwcap：
// HWCAP_ASIMDFHM
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.FHM 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.fhm；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用半精度输入、单精度累加的向量乘加或乘减指令；不要用全半精度中间结果替代混合精度语义。
Asimdfhm => CapabilityDef { id: "features.asimdfhm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_ASIMDFHM"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_ASIMDFHM"), user: Implementation::constant("FPSIMD_ASIMDFHM") },
/// 数据无关时序控制
//
// hwcap：
// HWCAP_DIT
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.DIT 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.dit；仅选择本能力不输出 target-features。
//
//
// kernel：
// 按 cfg 核验并初始化 PSTATE.DIT，通过异常返回状态保持任务隔离；明确内核入口和用户任务的 DIT 策略。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 可在内核约定下控制 DIT；保证只覆盖架构指定指令的特定数据相关时序，不涵盖缓存、
// 内存访问模式或全部算法侧信道。
Dit => CapabilityDef { id: "features.dit", status: Status::Unimplemented,
 hwcap: Some("HWCAP_DIT"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DIT"), user: Implementation::constant("DIT") },
/// 额外 `load`/`store` 原子性保证
//
// hwcap：
// HWCAP_USCAT
//
// hardware：
// 逐核核验：ID_AA64MMFR2_EL1.AT 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +lse2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 按本项 cfg 核验 AT/LSE2，只有满足架构列出的访问大小、边界和 Normal 内存条件才可依赖增强原子性。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 手写同步代码必须逐条满足访问条件；本项不赋予所有未对齐 load/store 原子性，
// 也不解除语言层的数据竞争限制。
Uscat => CapabilityDef { id: "features.uscat", status: Status::Unimplemented,
 hwcap: Some("HWCAP_USCAT"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("USCAT"), user: Implementation::constant("USCAT") },
/// 带立即数偏移的 `RCpc` `load`
//
// hwcap：
// HWCAP_ILRCPC
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.LRCPC 为 0b0010/0b0011；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.rcpc2；仅选择本能力不输出 target-features。
//
//
// kernel：
// 在基础 RCpc 上核验 LRCPC 的增强等级；审查带偏移量的访问、地址异常和所需内存序，无新任务状态。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 LDAPUR/STLUR 等带立即数偏移的 acquire/release 形式；有效地址及宽度必须满足指令约束。
Ilrcpc => CapabilityDef { id: "features.ilrcpc", status: Status::Unimplemented,
 hwcap: Some("HWCAP_ILRCPC"), requires: &[Capability::Lrcpc], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ILRCPC"), user: Implementation::constant("ILRCPC") },
/// 条件标志操作
//
// hwcap：
// HWCAP_FLAGM
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.TS 为 0b0001/0b0010；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.flagm；仅选择本能力不输出 target-features。
//
//
// kernel：
// 按本项 cfg 检查 TS 字段；NZCV 已属于通常的异常上下文，无额外保存区。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 CFINV、RMIF、SETF8/SETF16 等操作条件标志；内联汇编正确声明条件码被修改。
Flagm => CapabilityDef { id: "features.flagm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_FLAGM"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FLAGM"), user: Implementation::constant("FLAGM") },
/// 推测 `Store` `Bypass` 控制
//
// hwcap：
// HWCAP_SSBS
//
// hardware：
// 逐核核验：ID_AA64PFR1_EL1.SSBS 为 0b0010；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.ssbs；仅选择本能力不输出 target-features。
//
//
// kernel：
// 核验可直接控制 SSBS 的等级，初始化任务 PSTATE.SSBS 及异常入口策略；
// 应用 SSBS 更新同步类勘误并维护切换语义。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按照内核策略控制或依赖推测存储旁路限制；控制位含义、开销和适用漏洞范围要与具体缓解方案一致。
Ssbs => CapabilityDef { id: "features.ssbs", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SSBS"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("SSBS"), user: Implementation::constant("SSBS") },
/// 推测屏障指令
//
// hwcap：
// HWCAP_SB
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.SB 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.sb；仅选择本能力不输出 target-features。
//
//
// kernel：
// 核验 SB 后在已审计的推测边界发出屏障；它不增加任务状态，放置位置仍由具体缓解算法决定。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在需要限制推测执行的序列中使用 SB；不能替代普通内存排序屏障或自动消除全部侧信道。
Sb => CapabilityDef { id: "features.sb", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SB"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("SB"), user: Implementation::constant("SB") },
/// 地址指针认证
//
// hwcap：
// HWCAP_PACA
//
// hardware：
// 逐核检查 ID_AA64ISAR1_EL1.APA/API 或 ID_AA64ISAR2_EL1.APA3 中的地址认证算法及等级；
// 固件须允许 EL1 管理认证控制和密钥。
// 区分 QARMA3、QARMA5 和实现定义算法；跨核运行须满足相同算法及相关参数约定，
// 不能只检查存在任意 PAC 算法。
//
//
// compiler：
// 全局代码生成另选 codegen.pauth；仅选择本能力不输出 target-features。
// branch-protection=pac-ret 是另行验证的插桩候选；与其他 branch-protection 选项合并为统一策略，
// 不在此直接输出。
// 核对 ELF 属性、汇编边界和链接生成的跳板；ISA 开关不替代插桩。
//
//
// kernel：
// 检查地址认证算法及跨核兼容性，配置 SCTLR_EL1 的地址认证使能；
// 初始化并隔离 APIA/APIB/APDA/APDB 密钥，处理任务切换。
// 算法兼容检查是本能力的必要实现，任务迁移必须核验；板级算法约束的具体参数仍待定义，
// 不另设能力开关。
// 内核密钥必须在首段签名代码之前建立，不能与用户任务混用。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按统一 ABI 签名和认证代码/数据指针，遵守指针标签、VA 位宽和密钥生命周期；
// 返回地址保护还需要编译器插桩及汇编入口配套。
// 所有传递带签名指针的组件遵守统一算法约定，不能在不兼容算法间直接复用签名指针。
Paca => CapabilityDef { id: "features.paca", status: Status::Unimplemented,
 hwcap: Some("HWCAP_PACA"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: true, kernel: Implementation::constant("PACA"), user: Implementation::constant("PACA") },
/// 通用指针认证
//
// hwcap：
// HWCAP_PACG
//
// hardware：
// 逐核检查 ID_AA64ISAR1_EL1.GPA/GPI 或 ID_AA64ISAR2_EL1.GPA3 中的通用认证算法；
// 固件须允许 EL1 管理 APGA 密钥，跨核算法须兼容。
// 区分 QARMA3、QARMA5 和实现定义算法，所有可运行 CPU 必须满足共同算法及相关参数约定。
//
//
// compiler：
// 全局代码生成另选 codegen.pauth；仅选择本能力不输出 target-features。
//
//
// kernel：
// 检查通用认证算法及跨核兼容性，初始化并隔离 APGAKey_EL1，保存和恢复任务密钥；
// 内核使用时建立独立密钥生命周期。
// 算法兼容检查是本能力的必要实现，避免迁移后同一认证码验证结果不同；
// 板级算法约束的具体参数仍待定义，不另设能力开关。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 PACGA 构造认证码并由协议完成比较、存储和重放防护；算法兼容、密钥归属与认证数据布局必须明确。
// 使用 PACGA 的组件遵守相同的密钥和算法生命周期约定，没有独立于本能力的算法选择指令开关。
Pacg => CapabilityDef { id: "features.pacg", status: Status::Unimplemented,
 hwcap: Some("HWCAP_PACG"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: true, kernel: Implementation::constant("PACG"), user: Implementation::constant("PACG") },
/// 受保护控制栈
//
// hwcap：
// HWCAP_GCS
//
// hardware：
// 逐核核验：ID_AA64PFR1_EL1.GCS 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// LLVM 参考名称为 +gcs；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 核对 GCS ELF/调用约定支持；加载器/栈启动代码适配，具体工具链接口待验证。
//
//
// kernel：
// 分配并保护控制栈，设置 GCSCRE0_EL1/GCSPR_EL0 等控制和指针；管理任务创建、切换、
// 销毁以及越界和返回不匹配异常。
// 控制栈空间须预先预算，避免在调用热路径分配。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 程序、库和加载器遵守 GCS 调用与返回协议；处理线程启动、非局部跳转、异常展开和协程换栈，
// 不能任意改写控制栈。
Gcs => CapabilityDef { id: "features.gcs", status: Status::Unimplemented,
 hwcap: Some("HWCAP_GCS"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GCS"), user: Implementation::constant("GCS") },
/// 比较并分支
//
// hwcap：
// HWCAP_CMPBR
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.CSSC 为 0b0010；其他编码须按规范确认。
//
//
// compiler：
// LLVM 参考名称为 +cmpbr；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 CSSC 的比较分支扩展等级；使用普通寄存器和控制流，无新增任务状态。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用比较并分支形式缩短指令序列，遵守立即数、寄存器宽度和分支距离限制。
Cmpbr => CapabilityDef { id: "features.cmpbr", status: Status::Unimplemented,
 hwcap: Some("HWCAP_CMPBR"), requires: &[Capability::Cssc], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CMPBR"), user: Implementation::constant("CMPBR") },
/// 浮点转换扩展
//
// hwcap：
// HWCAP_FPRCVT
//
// hardware：
// 逐核核验：ID_AA64ISAR3_EL1.FPRCVT 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// LLVM 参考名称为 +fprcvt；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用新增浮点转换指令时核对源/目标格式、舍入、越界及异常语义；不能从基础浮点能力推定本扩展存在。
Fprcvt => CapabilityDef { id: "features.fprcvt", status: Status::Unimplemented,
 hwcap: Some("HWCAP_FPRCVT"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FPRCVT"), user: Implementation::constant("FPSIMD_FPRCVT") },
/// `FP8` 矩阵乘，单精度累加
//
// hwcap：
// HWCAP_F8MM8
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8MM8 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// LLVM 参考名称为 +f8f32mm；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP8 输入、FP32 累加的矩阵乘指令，核对矩阵块布局、FP8 格式和 FPMR 模式。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8mm8 => CapabilityDef { id: "features.f8mm8", status: Status::Unimplemented,
 hwcap: Some("HWCAP_F8MM8"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8MM8"), user: Implementation::constant("FPSIMD_F8MM8") },
/// `FP8` 矩阵乘，半精度累加
//
// hwcap：
// HWCAP_F8MM4
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8MM4 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// LLVM 参考名称为 +f8f16mm；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP8 输入、FP16 累加的矩阵乘指令，核对矩阵块布局、FP8 格式和 FPMR 模式。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8mm4 => CapabilityDef { id: "features.f8mm4", status: Status::Unimplemented,
 hwcap: Some("HWCAP_F8MM4"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8MM4"), user: Implementation::constant("FPSIMD_F8MM4") },
/// `SVE` 半精度矩阵乘
//
// hwcap：
// HWCAP_SVE_F16MM
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.F16MM 为 0b0001；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-f16f32mm；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 半精度矩阵输入、单精度累加的矩阵乘指令，核对输入排列、VL 和结果精度。
SveF16mm => CapabilityDef { id: "features.sve_f16mm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SVE_F16MM"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_F16MM"), user: Implementation::constant("FPSIMD_SVE_F16MM") },
/// `SVE` 元素排列扩展
//
// hwcap：
// HWCAP_SVE_ELTPERM
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.ELTPERM 为 0b0001；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 元素排列扩展，按具体指令核对元素宽度、索引范围及跨向量重排规则。
SveEltperm => CapabilityDef { id: "features.sve_eltperm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SVE_ELTPERM"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_ELTPERM"), user: Implementation::constant("FPSIMD_SVE_ELTPERM") },
/// `SVE` 多向量 `AES`/`PMULL`
//
// hwcap：
// HWCAP_SVE_AES2
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.AES 为 0b0011；其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-aes2；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用多向量 AES/PMULL 指令并满足寄存器分组约束；基本 SVE AES 支持不足以证明此等级。
SveAes2 => CapabilityDef { id: "features.sve_aes2", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SVE_AES2"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_AES2"), user: Implementation::constant("FPSIMD_SVE_AES2") },
/// `SVE` `BF16` 缩放
//
// hwcap：
// HWCAP_SVE_BFSCALE
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.B16B16 为 0b0010；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-bfscale；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 BF16 的缩放操作，核对指数缩放、特殊值与舍入语义；须有非拓宽 BF16 的基础支持。
SveBfscale => CapabilityDef { id: "features.sve_bfscale", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SVE_BFSCALE"), requires: &[Capability::SveB16b16], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_BFSCALE"), user: Implementation::constant("FPSIMD_SVE_BFSCALE") },
/// `SVE` 2.2
//
// hwcap：
// HWCAP_SVE2P2
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.SVEver 为 0b0011；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve2p2；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 2.2 新增指令时确认具体编码及操作数限制；不能从版本号推定所有可选密码、矩阵子扩展存在。
Sve2p2 => CapabilityDef { id: "features.sve2p2", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SVE2P2"), requires: &[Capability::Sve2p1], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE2P2"), user: Implementation::constant("FPSIMD_SVE2P2") },
/// `SME` 2.2
//
// hwcap：
// HWCAP_SME2P2
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SMEver 为 0b0011；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// LLVM 参考名称为 +sme2p2；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SME 2.2 新增指令，核对模式和操作数约束；版本支持不等于所有 FP8、密码或稀疏矩阵子扩展可用。
Sme2p2 => CapabilityDef { id: "features.sme2p2", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SME2P2"), requires: &[Capability::Sme2p1], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME2P2"), user: Implementation::constant("FPSIMD_SME2P2") },
/// `SME` 流式位排列
//
// hwcap：
// HWCAP_SME_SBITPERM
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SBitPerm 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// LLVM 参考名称为 +ssve-bitperm；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式模式使用位排列指令；非流式 SVE 位排列能力与此项分开验证。
SmeSbitperm => CapabilityDef { id: "features.sme_sbitperm", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SME_SBITPERM"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SBITPERM"), user: Implementation::constant("FPSIMD_SME_SBITPERM") },
/// `SME` 流式 `AES`
//
// hwcap：
// HWCAP_SME_AES
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.AES 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// LLVM 参考名称为 +ssve-aes；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式模式使用 AES 相关指令，核对寄存器分组与模式；普通 ASIMD/SVE AES 通告不代替此项。
SmeAes => CapabilityDef { id: "features.sme_aes", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SME_AES"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_AES"), user: Implementation::constant("FPSIMD_SME_AES") },
/// `SME` 流式指数近似
//
// hwcap：
// HWCAP_SME_SFEXPA
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SFEXPA 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// LLVM 参考名称为 +ssve-fexpa；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式模式使用指数近似指令，按其近似误差及输入范围设计后续计算。
SmeSfexpa => CapabilityDef { id: "features.sme_sfexpa", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SME_SFEXPA"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SFEXPA"), user: Implementation::constant("FPSIMD_SME_SFEXPA") },
/// `SME` 结构稀疏外积
//
// hwcap：
// HWCAP_SME_STMOP
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.STMOP 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// LLVM 参考名称为 +sme-tmop；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用结构稀疏外积指令，按规定编码稀疏元数据、输入排列及 ZA 更新区域。
SmeStmop => CapabilityDef { id: "features.sme_stmop", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SME_STMOP"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_STMOP"), user: Implementation::constant("FPSIMD_SME_STMOP") },
/// `SME` 四分之一 `tile` 外积
//
// hwcap：
// HWCAP_SME_SMOP4
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SMOP4 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// LLVM 参考名称为 +sme-mop4；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用四分之一 tile 的外积操作，按指令选择正确的 ZA 区域与数据排列，避免覆盖其他累加结果。
SmeSmop4 => CapabilityDef { id: "features.sme_smop4", status: Status::Unimplemented,
 hwcap: Some("HWCAP_SME_SMOP4"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SMOP4"), user: Implementation::constant("FPSIMD_SME_SMOP4") },
/// 清缓存至深持久化点 `PoDP`
//
// hwcap：
// HWCAP2_DCPODP
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.DPB 为 0b0010；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.dpb2；仅选择本能力不输出 target-features。
//
//
// kernel：
// 在基础持久化维护上核验更深 PoDP 的支持和平台保证，配置 DC CVADP 访问权限及必要的异常处理。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 用 DC CVADP 清到深持久化点，并执行协议要求的屏障；持久化范围须由板级存储和电源域共同保证。
Dcpodp => CapabilityDef { id: "features.dcpodp", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_DCPODP"), requires: &[Capability::Dcpop], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DCPODP"), user: Implementation::constant("DCPODP") },
/// `SVE` 2
//
// hwcap：
// HWCAP2_SVE2
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.SVEver 为 0b0001/0b0010/0b0011；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 全局代码生成另选 codegen.sve2；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE2 增加的整数、定点及排列指令；SVE AES、PMULL、SHA3、SM4 等可选子扩展仍分别选择。
Sve2 => CapabilityDef { id: "features.sve2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVE2"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE2"), user: Implementation::constant("FPSIMD_SVE2") },
/// `SVE` `AES`
//
// hwcap：
// HWCAP2_SVEAES
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.AES 为 0b0001/0b0010/0b0011；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-aes；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// sve-aes 关联 AES 和 PMULL 能力，未来启用时须同时核验相关子等级，不能只凭基础 AES 放行。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 形式的 AES 轮运算；完整密钥扩展、轮调度和工作模式由密码库实现，PMULL128 另行检查。
Sveaes => CapabilityDef { id: "features.sveaes", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEAES"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEAES"), user: Implementation::constant("FPSIMD_SVEAES") },
/// `SVE` `PMULL128`
//
// hwcap：
// HWCAP2_SVEPMULL
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.AES 为 0b0010/0b0011；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-aes；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// sve-aes 关联 AES 和 PMULL 能力，未来启用时须同时核验相关子等级，不能只凭基础 AES 放行。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 的 64×64→128 位多项式乘法构造 GHASH 等算法；与普通整数乘法及较窄多项式形式分开。
Svepmull => CapabilityDef { id: "features.svepmull", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEPMULL"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEPMULL"), user: Implementation::constant("FPSIMD_SVEPMULL") },
/// `SVE` 位排列
//
// hwcap：
// HWCAP2_SVEBITPERM
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.BitPerm 为 0b0001；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-bitperm；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 BDEP/BEXT/BGRP 等位排列指令，明确位选择掩码和每个元素内的排列语义。
Svebitperm => CapabilityDef { id: "features.svebitperm", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEBITPERM"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEBITPERM"), user: Implementation::constant("FPSIMD_SVEBITPERM") },
/// `SVE` `SHA`-3 辅助运算
//
// hwcap：
// HWCAP2_SVESHA3
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.SHA3 为 0b0001；其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-sha3；尚未确认可作为当前 rustc 参数使用，不直接输出。
// LLVM 的 sve-sha3 还依赖普通 sha3 开关；
// 未来接入时须核验普通 SHA-3/SHA-512 及其隐含能力的完整编译约束。
// 编译器开关之间的依赖不改变 HWCAP2_SVESHA3 的硬件含义，不能据此承诺本项支持 SHA-512 专用指令。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 RAX1 等 SVE SHA-3 辅助操作组织 Keccak 运算；状态布局、填充和完整摘要仍由软件实现。
// HWCAP2_SVESHA3 不承诺 SHA-512 专用指令；使用那些指令须另满足 features.sha512 的能力约束。
Svesha3 => CapabilityDef { id: "features.svesha3", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVESHA3"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVESHA3"), user: Implementation::constant("FPSIMD_SVESHA3") },
/// `SVE` `SM4`
//
// hwcap：
// HWCAP2_SVESM4
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.SM4 为 0b0001；其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// LLVM 参考名称为 +sve-sm4；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 的 SM4 轮运算和密钥扩展指令；按实际 VL 组织并行分组，工作模式仍由密码库负责。
Svesm4 => CapabilityDef { id: "features.svesm4", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVESM4"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVESM4"), user: Implementation::constant("FPSIMD_SVESM4") },
/// 更多条件标志操作
//
// hwcap：
// HWCAP2_FLAGM2
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.TS 为 0b0010；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +flagm2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 TS 的 FLAGM2 等级；AXFLAG/XAFLAG 修改的 NZCV 随通常异常上下文保存。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 AXFLAG/XAFLAG 转换浮点比较的条件标志表示；明确输入标志与输出谓词，
// 不能作为普通比较的任意替换。
Flagm2 => CapabilityDef { id: "features.flagm2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_FLAGM2"), requires: &[Capability::Flagm], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FLAGM2"), user: Implementation::constant("FLAGM2") },
/// 按整数范围舍入浮点数
//
// hwcap：
// HWCAP2_FRINT
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.FRINTTS 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.frintts；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用按 32/64 位整数范围约束的浮点舍入指令；选择是否产生浮点异常的形式并核对越界结果。
Frint => CapabilityDef { id: "features.frint", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_FRINT"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FRINT"), user: Implementation::constant("FPSIMD_FRINT") },
/// `SVE` 整数矩阵乘
//
// hwcap：
// HWCAP2_SVEI8MM
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.I8MM 为 0b0001；其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 全局代码生成另选 codegen.sve 与 codegen.i8mm；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 整数矩阵乘指令，核对输入有符号性、每段矩阵排列和累加宽度；
// 普通 ASIMD 的 I8MM 需独立核验。
Svei8mm => CapabilityDef { id: "features.svei8mm", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEI8MM"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEI8MM"), user: Implementation::constant("FPSIMD_SVEI8MM") },
/// `SVE` 单精度矩阵乘
//
// hwcap：
// HWCAP2_SVEF32MM
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.F32MM 为 0b0001；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 全局代码生成另选 codegen.f32mm；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 的单精度矩阵乘累加，按指令规定排列矩阵块并评估累加误差；
// 基础 SVE 的普通浮点乘加不能证明本项存在。
Svef32mm => CapabilityDef { id: "features.svef32mm", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEF32MM"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEF32MM"), user: Implementation::constant("FPSIMD_SVEF32MM") },
/// `SVE` 双精度矩阵乘
//
// hwcap：
// HWCAP2_SVEF64MM
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.F64MM 为 0b0001；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 全局代码生成另选 codegen.f64mm；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 的双精度矩阵乘累加，按规定的分块排列和 VL 组织数据；测量寄存器压力及累加误差。
Svef64mm => CapabilityDef { id: "features.svef64mm", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEF64MM"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEF64MM"), user: Implementation::constant("FPSIMD_SVEF64MM") },
/// `SVE` `BF16`
//
// hwcap：
// HWCAP2_SVEBF16
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.BF16 为 0b0001/0b0010；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 全局代码生成另选 codegen.sve 与 codegen.bf16；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 的 BF16 转换、点积及矩阵运算，匹配 BF16 数据布局和累加精度；不能以普通 FP16 代替。
Svebf16 => CapabilityDef { id: "features.svebf16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVEBF16"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEBF16"), user: Implementation::constant("FPSIMD_SVEBF16") },
/// `SIMD` 整数矩阵乘
//
// hwcap：
// HWCAP2_I8MM
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.I8MM 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.i8mm；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用整数矩阵乘及相关点积指令，明确输入有符号性、矩阵排列和累加宽度；
// 普通矩阵代码不保证自动采用这些指令。
I8mm => CapabilityDef { id: "features.i8mm", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_I8MM"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_I8MM"), user: Implementation::constant("FPSIMD_I8MM") },
/// 标量/`SIMD` `BF16`
//
// hwcap：
// HWCAP2_BF16
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.BF16 为 0b0001/0b0010；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 全局代码生成另选 codegen.bf16；仅选择本能力不输出 target-features。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 BF16 转换、点积或矩阵乘指令；BF16 的指数和尾数范围不同于 IEEE 半精度，
// 数据布局与误差预算须匹配。
Bf16 => CapabilityDef { id: "features.bf16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_BF16"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_BF16"), user: Implementation::constant("FPSIMD_BF16") },
/// 数据聚集提示屏障
//
// hwcap：
// HWCAP2_DGH
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.DGH 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 DGH 能力并在设备协议要求的位置发出提示；无需新任务状态，不能删掉必要的 DMB/DSB。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在允许聚集的内存访问边界使用 DGH，限制数据聚集范围；它不是通用完成或排序屏障。
Dgh => CapabilityDef { id: "features.dgh", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_DGH"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DGH"), user: Implementation::constant("DGH") },
/// `RNDR`/`RNDRRS` 硬件随机数
//
// hwcap：
// HWCAP2_RNG
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.RNDR 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.rand；仅选择本能力不输出 target-features。
//
//
// kernel：
// 核验 RNDR/RNDRRS 及固件访问策略；实现失败状态处理和有界重试，明确熵源不可用时的行为，
// 无需新增任务状态。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 读取 RNDR/RNDRRS 后检查成功标志，不能将失败结果作为随机数；
// 安全随机接口仍需完整熵管理和 CSPRNG 策略。
Rng => CapabilityDef { id: "features.rng", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_RNG"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RNG"), user: Implementation::constant("RNG") },
/// 间接分支目标约束
//
// hwcap：
// HWCAP2_BTI
//
// hardware：
// 逐核核验：ID_AA64PFR1_EL1.BT 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.bti；仅选择本能力不输出 target-features。
// branch-protection=bti 是另行验证的插桩候选；与其他 branch-protection 选项合并为统一策略，
// 不在此直接输出。
// 保留/校验 GNU property 与入口/PLT/veneer；Moana 加载器须实际消费或采用等价固定契约。
//
//
// kernel：
// 核验 BTI，配置执行映射的 guarded 属性和相关控制；加载器审查 ELF GNU property，确保异常入口、
// 间接跳转目标和手写汇编具备合法 landing pad。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按 ABI 为间接调用/跳转入口生成对应 BTI，库、PLT、veneer 和汇编都须匹配；
// 仅打开 ISA 参数不会自动保护全部代码。
Bti => CapabilityDef { id: "features.bti", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_BTI"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("BTI"), user: Implementation::constant("BTI") },
/// 内存标记及 `tag` `check`
//
// hwcap：
// HWCAP2_MTE
//
// hardware：
// 逐核核验：ID_AA64PFR1_EL1.MTE 为 0b0010/0b0011；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.mte；仅选择本能力不输出 target-features。
// 若选择静态数据 tagging/编译器插桩，链接布局与运行库需共同适配；纯手动 tagging 无专用修复。
//
//
// kernel：
// 核验至少可作 tag 检查的 MTE 等级，建立 Tagged Normal 映射和访问控制；
// 分配/复用内存时初始化并清理 allocation tag，管理 GCR_EL1、RGSR_EL1 等任务控制和相关故障状态，
// 处理同步/异步异常及任务归属。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过运行库分配带 tag 指针和内存，保证 logical tag 与 allocation tag 关系正确；
// 选择检查模式并处理错误，普通编译的指针访问不会自动获得正确标签。
Mte => CapabilityDef { id: "features.mte", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_MTE"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE"), user: Implementation::constant("MTE") },
/// 计时器增强与自同步读取
//
// hwcap：
// HWCAP2_ECV
//
// hardware：
// 逐核核验：ID_AA64MMFR0_EL1.ECV 为 0b0001/0b0010；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +ecv，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 ECV 等级及计数器授权，提供 CNTVCTSS_EL0/CNTPCTSS_EL0 的自同步读取路径；计数频率、
// offset 和跨核连续性仍由计时器契约保证。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 获准后用自同步读取减少相邻 ISB 需求；本项不允许任意访问物理计数器，也不自动保证跨 CPU 读数连续。
Ecv => CapabilityDef { id: "features.ecv", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_ECV"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ECV"), user: Implementation::constant("ECV") },
/// 替代浮点行为控制
//
// hwcap：
// HWCAP2_AFP
//
// hardware：
// 逐核核验：ID_AA64MMFR1_EL1.AFP 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 核验 AFP，初始化 FPCR.AH/NEP/FIZ 并随 FPSIMD 上下文保存和恢复；明确任务创建时的模式，
// 不继承其他任务的浮点行为。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 仅在声明的 FPCR 模式下使用替代浮点语义；数学库、编译器假设与非正规数/NaN 行为须一致。
Afp => CapabilityDef { id: "features.afp", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_AFP"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_AFP"), user: Implementation::constant("FPSIMD_AFP") },
/// 倒数估计精度增强
//
// hwcap：
// HWCAP2_RPRES
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.RPRES 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用具有增强精度保证的倒数和倒数平方根估计结果；按该精度设计后续迭代，
// 不能将估计指令当成精确除法。
Rpres => CapabilityDef { id: "features.rpres", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_RPRES"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_RPRES"), user: Implementation::constant("FPSIMD_RPRES") },
/// 增强 `MTE`、非对称检查模式
//
// hwcap：
// HWCAP2_MTE3
//
// hardware：
// 逐核核验：ID_AA64PFR1_EL1.MTE 为 0b0011；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.mte；仅选择本能力不输出 target-features。
// 若选择静态数据 tagging/编译器插桩，链接布局与运行库需共同适配；纯手动 tagging 无专用修复。
//
//
// kernel：
// 在 MTE 状态和映射管理上核验 MTE3，支持读同步、写异步等非对称检查模式，并正确分配异步故障归属。
// 明确异步错误交付时机及内存回收条件；支持本能力不等于为任务自动选择非对称检查模式。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过运行库/内核接口选择检查模式；已有 +mte 不能证明 MTE3 可用，也不自动选择非对称检查。
// 不能将尚未收到异步报告当成访问已成功且无错误。
Mte3 => CapabilityDef { id: "features.mte3", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_MTE3"), requires: &[Capability::Mte], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE3"), user: Implementation::constant("MTE3") },
/// 流式向量与 `ZA` 矩阵状态
//
// hwcap：
// HWCAP2_SME
//
// hardware：
// 逐核核验：ID_AA64PFR1_EL1.SME 为 0b0001/0b0010；其他编码须按规范确认。
// 还须检查固件对 EL1/EL0 的访问授权及支持的向量长度；只有 ID 字段不足以运行用户代码。
//
//
// compiler：
// rustc 列出了 +sme，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 检查 SME、流式 VL 和固件授权，配置 CPACR_EL1.SMEN、SMCR_EL1 及 TPIDR2 访问；管理 SVCR.SM/ZA、
// 流式 Z/P、ZA、TPIDR2_EL0 和浮点状态。
// 板级必须给出 sme-svl-bits；配置 SMCR_EL1 后逐核核验实际 SVL 等于所选值，不接受静默缩短。
// ZA 寄存器数据占 (SVL / 8)² 字节，连同流式 Z/P、控制状态及适用的 FFR/ZT0 一并预算并预分配；
// 切换路径不分配。
// 流式 FFR 按 FA64 能力处理；非流式 SVE 另选，本项不隐含其支持。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式模式下进行向量/ZA 矩阵运算，显式管理模式转换和 ZA 生命周期；
// 调用非流式函数前遵守模式及共享/私有 ZA 的 ABI。
Sme => CapabilityDef { id: "features.sme", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME"), requires: &[Capability::Fp], conflicts: &[], parameters: &[Parameter::SmeSvlBits], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME"), user: Implementation::constant("FPSIMD_SME") },
/// `SME` `INT16` 到 `INT64` 外积
//
// hwcap：
// HWCAP2_SME_I16I64
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.I16I64 为 0b1111；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-i16i64，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 INT16 输入、INT64 累加的外积指令更新 ZA，正确选择有符号/无符号形式和 tile 切片。
SmeI16i64 => CapabilityDef { id: "features.sme_i16i64", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_I16I64"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_I16I64"), user: Implementation::constant("FPSIMD_SME_I16I64") },
/// `SME` `FP64` 外积
//
// hwcap：
// HWCAP2_SME_F64F64
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.F64F64 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-f64f64，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP64 输入及 FP64 累加的外积指令，评估舍入误差并遵守 ZA 的双精度布局。
SmeF64f64 => CapabilityDef { id: "features.sme_f64f64", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_F64F64"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F64F64"), user: Implementation::constant("FPSIMD_SME_F64F64") },
/// `SME` `INT8` 到 `INT32` 外积
//
// hwcap：
// HWCAP2_SME_I8I32
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.I8I32 为 0b1111；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// 关联的 SME/SME2 总开关覆盖多种操作，未来接入前必须补齐其全部硬件子能力约束，
// 不能仅凭本条就输出总开关。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 INT8 输入、INT32 累加的外积指令；明确符号扩展、饱和/溢出规则和 ZA tile 布局。
SmeI8i32 => CapabilityDef { id: "features.sme_i8i32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_I8I32"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_I8I32"), user: Implementation::constant("FPSIMD_SME_I8I32") },
/// `SME` `FP16` 到 `FP32` 外积
//
// hwcap：
// HWCAP2_SME_F16F32
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.F16F32 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// 关联的 SME/SME2 总开关覆盖多种操作，未来接入前必须补齐其全部硬件子能力约束，
// 不能仅凭本条就输出总开关。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP16 输入、FP32 累加的外积运算；混合精度结果不能用全 FP16 运算代替。
SmeF16f32 => CapabilityDef { id: "features.sme_f16f32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_F16F32"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F16F32"), user: Implementation::constant("FPSIMD_SME_F16F32") },
/// `SME` `BF16` 到 `FP32` 外积
//
// hwcap：
// HWCAP2_SME_B16F32
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.B16F32 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// 关联的 SME/SME2 总开关覆盖多种操作，未来接入前必须补齐其全部硬件子能力约束，
// 不能仅凭本条就输出总开关。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 BF16 输入、FP32 累加的外积运算；数据格式、舍入与 FP16 不同。
SmeB16f32 => CapabilityDef { id: "features.sme_b16f32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_B16F32"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_B16F32"), user: Implementation::constant("FPSIMD_SME_B16F32") },
/// `SME` `FP32` 外积
//
// hwcap：
// HWCAP2_SME_F32F32
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.F32F32 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// 关联的 SME/SME2 总开关覆盖多种操作，未来接入前必须补齐其全部硬件子能力约束，
// 不能仅凭本条就输出总开关。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP32 输入和累加的外积指令更新 ZA；按流式 VL 分块并处理尾部谓词。
SmeF32f32 => CapabilityDef { id: "features.sme_f32f32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_F32F32"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F32F32"), user: Implementation::constant("FPSIMD_SME_F32F32") },
/// 流式模式中支持完整 `A64` 指令集
//
// hwcap：
// HWCAP2_SME_FA64
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.FA64 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-fa64，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 在 SME 基础上核验 FA64，配置 SMCR_EL1.FA64；补齐流式模式下 FFR 的初始化及保存恢复，
// 审查额外允许指令涉及的访问控制。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 仅在 FA64 可用时于流式模式执行其额外允许的 A64 指令；
// 流式 SVE 的 FFR 使用和跨模式调用仍需遵守状态约定。
SmeFa64 => CapabilityDef { id: "features.sme_fa64", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_FA64"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_FA64"), user: Implementation::constant("FPSIMD_SME_FA64") },
/// 带超时的 `WFE`/`WFI`
//
// hwcap：
// HWCAP2_WFXT
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.WFXT 为 0b0010；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +wfxt，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 WFxT 与固件陷入策略，分别配置 WFET/WFIT 的授权；
// 调度器不能把等待指令退出等同于收到中断或等待条件成立。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按计数器时间基准设置绝对超时，等待后重查条件；用户 WFIT 的执行权限独立于 WFET，
// 本项不依赖或生成 EVTSTRM。
Wfxt => CapabilityDef { id: "features.wfxt", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_WFXT"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("WFXT"), user: Implementation::constant("WFXT") },
/// 增强 `BF16` 运算语义
//
// hwcap：
// HWCAP2_EBF16
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.BF16 为 0b0010；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按增强 BF16 语义使用已有 BF16 运算；精度和舍入保证来自硬件子能力，
// 不能仅凭编译器允许 BF16 指令判断。
Ebf16 => CapabilityDef { id: "features.ebf16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_EBF16"), requires: &[Capability::Bf16], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_EBF16"), user: Implementation::constant("FPSIMD_EBF16") },
/// `SVE` 增强 `BF16` 运算语义
//
// hwcap：
// HWCAP2_SVE_EBF16
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.BF16 为 0b0010；其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 依赖增强 BF16 的精度及舍入语义组织 SVE 运算；只打开基础 BF16 指令选项不能承诺增强行为。
SveEbf16 => CapabilityDef { id: "features.sve_ebf16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVE_EBF16"), requires: &[Capability::Svebf16], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_EBF16"), user: Implementation::constant("FPSIMD_SVE_EBF16") },
/// 常用短指令序列扩展
//
// hwcap：
// HWCAP2_CSSC
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.CSSC 为 0b0001/0b0010；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +cssc，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验基础 CSSC 指令支持；无需额外任务状态，编译器可能在普通整数运算中选择这些指令，
// 检测必须足够早。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用新增整数最小值、最大值、位计数等短序列指令；不由此推定后续 CMPBR 等级可用。
Cssc => CapabilityDef { id: "features.cssc", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_CSSC"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CSSC"), user: Implementation::constant("CSSC") },
/// 范围预取
//
// hwcap：
// HWCAP2_RPRFM
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.RPRFM 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 RPRFM 支持，限定合法地址范围和预取参数；不建立额外寄存器上下文。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按数据跨度与访问模式发出范围预取提示；不能依赖预取完成性或用它验证地址可访问，
// 收益需在实际工作负载测量。
Rprfm => CapabilityDef { id: "features.rprfm", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_RPRFM"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RPRFM"), user: Implementation::constant("RPRFM") },
/// `SVE` 2.1
//
// hwcap：
// HWCAP2_SVE2P1
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.SVEver 为 0b0010/0b0011；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// rustc 列出了 +sve2p1，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SVE 2.1 的新增谓词与多向量等操作；函数签名、谓词状态和 VL 约束遵守对应 ABI。
Sve2p1 => CapabilityDef { id: "features.sve2p1", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVE2P1"), requires: &[Capability::Sve2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE2P1"), user: Implementation::constant("FPSIMD_SVE2P1") },
/// `SME` 2，含 `ZT0` 状态
//
// hwcap：
// HWCAP2_SME2
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SMEver 为 0b0001/0b0010/0b0011；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 在 SME 状态管理上独立检查 SMEver，管理对 ZT0 的访问并增加 512 位 ZT0 的初始化、保存和恢复；切换、
// 异常及跨任务复用不能泄漏其内容。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SME2 的多向量与矩阵操作，按 ABI 管理 ZT0 查表状态和 ZA 生命周期；
// SME 基础支持不能替代 SME2 检查。
Sme2 => CapabilityDef { id: "features.sme2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME2"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME2"), user: Implementation::constant("FPSIMD_SME2") },
/// `SME` 2.1
//
// hwcap：
// HWCAP2_SME2P1
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SMEver 为 0b0010/0b0011；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme2p1，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 涉及 ZT0 的操作依赖 SME2 保存恢复。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SME 2.1 的新增操作，遵守流式模式、向量分组及 ZA/ZT0 的调用约定；可选数据类型仍独立选择。
Sme2p1 => CapabilityDef { id: "features.sme2p1", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME2P1"), requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME2P1"), user: Implementation::constant("FPSIMD_SME2P1") },
/// `SME` `INT16` 到 `INT32` 运算
//
// hwcap：
// HWCAP2_SME_I16I32
//
// hardware：
// 在已核验基础 SME 后，逐核检查 ID_AA64SMFR0_EL1.I16I32 为 0b0101；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// 关联的 SME/SME2 总开关覆盖多种操作，未来接入前必须补齐其全部硬件子能力约束，
// 不能仅凭本条就输出总开关。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 涉及 ZT0 的操作依赖 SME2 保存恢复。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 INT16 输入、INT32 累加的运算，按对应指令核对分组、符号性与累加宽度。
SmeI16i32 => CapabilityDef { id: "features.sme_i16i32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_I16I32"), requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_I16I32"), user: Implementation::constant("FPSIMD_SME_I16I32") },
/// `SME` 二进制整数矩阵运算
//
// hwcap：
// HWCAP2_SME_BI32I32
//
// hardware：
// 在已核验基础 SME 后，逐核检查 ID_AA64SMFR0_EL1.BI32I32 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
// 关联的 SME/SME2 总开关覆盖多种操作，未来接入前必须补齐其全部硬件子能力约束，
// 不能仅凭本条就输出总开关。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 涉及 ZT0 的操作依赖 SME2 保存恢复。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用二进制整数矩阵运算，按指令规则编码位矩阵、组织分组及解释 INT32 累加结果。
SmeBi32i32 => CapabilityDef { id: "features.sme_bi32i32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_BI32I32"), requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_BI32I32"), user: Implementation::constant("FPSIMD_SME_BI32I32") },
/// `SME` 非拓宽 `BF16` 运算
//
// hwcap：
// HWCAP2_SME_B16B16
//
// hardware：
// 在已核验基础 SME 后，逐核检查 ID_AA64SMFR0_EL1.B16B16 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-b16b16，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 BF16 输入和 BF16 结果的非拓宽运算；明确中间结果精度，不能沿用 BF16 到 FP32 的误差假设。
SmeB16b16 => CapabilityDef { id: "features.sme_b16b16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_B16B16"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_B16B16"), user: Implementation::constant("FPSIMD_SME_B16B16") },
/// `SME` 非拓宽 `FP16` 运算
//
// hwcap：
// HWCAP2_SME_F16F16
//
// hardware：
// 在已核验基础 SME 后，逐核检查 ID_AA64SMFR0_EL1.F16F16 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-f16f16，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP16 输入和 FP16 结果的非拓宽运算，核对溢出、舍入和 ZA/向量的元素布局。
SmeF16f16 => CapabilityDef { id: "features.sme_f16f16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_F16F16"), requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F16F16"), user: Implementation::constant("FPSIMD_SME_F16F16") },
/// 硬件 `memcpy`/`memset` 序列
//
// hwcap：
// HWCAP2_MOPS
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.MOPS 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +mops，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 MOPS，配置 SCTLR_EL1.MSCEn 等访问控制；实现 MOPS 异常和序列重启，
// 维护被改写的地址/长度寄存器，覆盖缺页、抢占和迁核。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用匹配的 prologue/main/epilogue 复制或填充序列，遵守操作数约束；
// 库的 memcpy/memset 替换必须支持异常后重启语义。
Mops => CapabilityDef { id: "features.mops", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_MOPS"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MOPS"), user: Implementation::constant("MOPS") },
/// 提示一致分支
//
// hwcap：
// HWCAP2_HBC
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.BC 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +hbc，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 HBC；BC.cond 的条件标志使用普通上下文，内核无需额外状态区。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在符合分支行为的地方使用一致分支提示；提示不改变条件分支的逻辑结果，收益需实测。
Hbc => CapabilityDef { id: "features.hbc", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_HBC"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("HBC"), user: Implementation::constant("HBC") },
/// `SVE` 非拓宽 `BF16` 运算
//
// hwcap：
// HWCAP2_SVE_B16B16
//
// hardware：
// 逐核核验：ID_AA64PFR0_EL1.SVE 为 0b0001 且 ID_AA64ZFR0_EL1.B16B16 为 0b0001/0b0010；
// 其他编码须按规范确认。
// 读取 ZFR0 前先核验基础 SVE，所选 VL 必须在所有运行 CPU 上可用。
//
//
// compiler：
// rustc 列出了 +sve-b16b16，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 ZFR0 子能力；复用 SVE 的 Z/P/FFR、固定 VL 及任务隔离，不另建重复上下文。
// 基础 SVE 或某个版本号不能替代本子字段检查。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用不拓宽到 FP32 的 BF16 运算，按 BF16 中间结果评估舍入、溢出和误差。
SveB16b16 => CapabilityDef { id: "features.sve_b16b16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SVE_B16B16"), requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_B16B16"), user: Implementation::constant("FPSIMD_SVE_B16B16") },
/// 更多 `RCpc` `load`/`store`
//
// hwcap：
// HWCAP2_LRCPC3
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.LRCPC 为 0b0011；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +rcpc3，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 LRCPC3 等级，逐项审查新增成对和向量访问的对齐、原子性与内存序；
// 特定向量形式另依赖 FPSIMD 授权。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 按指令定义使用新增 RCpc load/store；需要向量寄存器的形式还须选用 ASIMD 及其上下文支持。
Lrcpc3 => CapabilityDef { id: "features.lrcpc3", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_LRCPC3"), requires: &[Capability::Ilrcpc], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LRCPC3"), user: Implementation::constant("LRCPC3") },
/// 128 位原子操作扩展
//
// hwcap：
// HWCAP2_LSE128
//
// hardware：
// 逐核核验：ID_AA64ISAR0_EL1.Atomic 为 0b0011；其他编码须按规范确认。
//
//
// compiler：
// rustc 列出了 +lse128，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 核验 Atomic 字段对应的 LSE128 等级；审查 CASP 以外的新增 128 位原子操作、内存类型和 16 字节对齐，
// 无新增任务寄存器。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过明确的 128 位原子接口或汇编使用新增操作，核对原子性与内存序；
// 编译器支持本项不等于 Rust 自动提供所有 128 位原子 API。
Lse128 => CapabilityDef { id: "features.lse128", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_LSE128"), requires: &[Capability::Atomics], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LSE128"), user: Implementation::constant("LSE128") },
/// 浮点模式寄存器
//
// hwcap：
// HWCAP2_FPMR
//
// hardware：
// 逐核检查 ID_AA64PFR2_EL1.FPMR=0b0001，确认相关寄存器访问被授权；
// 不要将寄存器存在与全部 FP8 格式/运算支持混为一谈。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 核验 FPMR 后建立合法初值，扩展任务浮点上下文保存/恢复 FPMR；它不属于原有 FPCR/FPSR 保存范围，
// FP8 运行前模式必须确定。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用受 FPMR 控制的指令时设置约定模式，在调用边界遵守寄存器保存约定；
// 仅支持 FPMR 不代表任一 FP8 运算或格式均存在。
Fpmr => CapabilityDef { id: "features.fpmr", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_FPMR"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FPMR"), user: Implementation::constant("FPSIMD_FPMR") },
/// `SIMD` 查找表运算
//
// hwcap：
// HWCAP2_LUT
//
// hardware：
// 逐核核验：ID_AA64ISAR2_EL1.LUT 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +lut，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 LUTI 等向量查表指令，按指令规定组织表和索引；它不是任意大小内存查找表的直接替代。
Lut => CapabilityDef { id: "features.lut", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_LUT"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_LUT"), user: Implementation::constant("FPSIMD_LUT") },
/// 浮点绝对值 `min`/`max`
//
// hwcap：
// HWCAP2_FAMINMAX
//
// hardware：
// 逐核核验：ID_AA64ISAR3_EL1.FAMINMAX 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +faminmax，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用按绝对值比较的浮点最小值/最大值运算，核对 NaN、正负零及相等绝对值时的选择语义。
Faminmax => CapabilityDef { id: "features.faminmax", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_FAMINMAX"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FAMINMAX"), user: Implementation::constant("FPSIMD_FAMINMAX") },
/// `FP8` 转换
//
// hwcap：
// HWCAP2_F8CVT
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8CVT 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +fp8，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// +fp8 涵盖一组格式/转换能力，未来接入时须完整核验其能力集合，不能只用本条硬件检查放行整个开关。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在 FP8 与较宽浮点格式之间转换，检查已选 FP8 格式、缩放、舍入、饱和及 NaN 编码。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8cvt => CapabilityDef { id: "features.f8cvt", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_F8CVT"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8CVT"), user: Implementation::constant("FPSIMD_F8CVT") },
/// `FP8` 乘加
//
// hwcap：
// HWCAP2_F8FMA
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8FMA 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +fp8fma，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP8 输入的乘加指令，核对实际累加格式、FPMR 缩放和舍入模式。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8fma => CapabilityDef { id: "features.f8fma", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_F8FMA"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8FMA"), user: Implementation::constant("FPSIMD_F8FMA") },
/// `FP8` 四路点积
//
// hwcap：
// HWCAP2_F8DP4
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8DP4 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +fp8dot4，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP8 四路点积，按指令布局排列四路输入并核对累加格式。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8dp4 => CapabilityDef { id: "features.f8dp4", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_F8DP4"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8DP4"), user: Implementation::constant("FPSIMD_F8DP4") },
/// `FP8` 两路点积
//
// hwcap：
// HWCAP2_F8DP2
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8DP2 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +fp8dot2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 FP8 两路点积，按指令布局排列两路输入并核对累加格式。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8dp2 => CapabilityDef { id: "features.f8dp2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_F8DP2"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8DP2"), user: Implementation::constant("FPSIMD_F8DP2") },
/// `FP8` `E4M3` 格式能力
//
// hwcap：
// HWCAP2_F8E4M3
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8E4M3 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +fp8，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// +fp8 涵盖一组格式/转换能力，未来接入时须完整核验其能力集合，不能只用本条硬件检查放行整个开关。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 以 E4M3 格式编码和解释 FP8 数据；本项只承诺格式，所用转换、点积或矩阵指令需另选。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8e4m3 => CapabilityDef { id: "features.f8e4m3", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_F8E4M3"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8E4M3"), user: Implementation::constant("FPSIMD_F8E4M3") },
/// `FP8` `E5M2` 格式能力
//
// hwcap：
// HWCAP2_F8E5M2
//
// hardware：
// 逐核核验：ID_AA64FPFR0_EL1.F8E5M2 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// rustc 列出了 +fp8，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// +fp8 涵盖一组格式/转换能力，未来接入时须完整核验其能力集合，不能只用本条硬件检查放行整个开关。
//
//
// kernel：
// 独立核验本项 FP8 子能力；依赖 FPSIMD 和 FPMR 初始化及任务切换保存。
// 格式位和运算位分别核验，不能用其中一个推定另一个。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 以 E5M2 格式编码和解释 FP8 数据；它与 E4M3 的动态范围和特殊值不同，运算指令需另选。
// 使用的运算与格式条目都须选择；内核必须保存 FPMR，普通内核代码不启用 FP8 指令生成。
F8e5m2 => CapabilityDef { id: "features.f8e5m2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_F8E5M2"), requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8E5M2"), user: Implementation::constant("FPSIMD_F8E5M2") },
/// `SME` 查表扩展
//
// hwcap：
// HWCAP2_SME_LUTV2
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.LUTv2 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-lutv2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 涉及 ZT0 的操作依赖 SME2 保存恢复。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 使用 SME 查表扩展并按指令初始化 ZT0/相关表状态，遵守索引和元素布局约束。
SmeLutv2 => CapabilityDef { id: "features.sme_lutv2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_LUTV2"), requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_LUTV2"), user: Implementation::constant("FPSIMD_SME_LUTV2") },
/// `SME` `FP8` 到 `FP16` 外积
//
// hwcap：
// HWCAP2_SME_F8F16
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.F8F16 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-f8f16，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 另依赖 FPMR 保存与恢复，并检查实际输入 FP8 格式。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 将已支持格式的 FP8 输入用于 FP16 累加的外积，预设 FPMR 并核对 ZA 布局和累加误差。
SmeF8f16 => CapabilityDef { id: "features.sme_f8f16", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_F8F16"), requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F8F16"), user: Implementation::constant("FPSIMD_SME_F8F16") },
/// `SME` `FP8` 到 `FP32` 外积
//
// hwcap：
// HWCAP2_SME_F8F32
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.F8F32 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +sme-f8f32，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 另依赖 FPMR 保存与恢复，并检查实际输入 FP8 格式。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 将已支持格式的 FP8 输入用于 FP32 累加的外积，预设 FPMR 并核对 ZA 布局和累加误差。
SmeF8f32 => CapabilityDef { id: "features.sme_f8f32", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_F8F32"), requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F8F32"), user: Implementation::constant("FPSIMD_SME_F8F32") },
/// 流式 `SVE` `FP8` 乘加
//
// hwcap：
// HWCAP2_SME_SF8FMA
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SF8FMA 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +ssve-fp8fma，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 另依赖 FPMR 保存与恢复，并检查实际输入 FP8 格式。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式向量模式使用 FP8 乘加，确认输入格式及 FPMR 模式；不能用普通非流式 FP8 支持推定本项存在。
SmeSf8fma => CapabilityDef { id: "features.sme_sf8fma", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_SF8FMA"), requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SF8FMA"), user: Implementation::constant("FPSIMD_SME_SF8FMA") },
/// 流式 `SVE` `FP8` 四路点积
//
// hwcap：
// HWCAP2_SME_SF8DP4
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SF8DP4 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +ssve-fp8dot4，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 另依赖 FPMR 保存与恢复，并检查实际输入 FP8 格式。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式向量模式使用 FP8 四路点积，正确组织四路输入和累加结果，并预设 FPMR。
SmeSf8dp4 => CapabilityDef { id: "features.sme_sf8dp4", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_SF8DP4"), requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SF8DP4"), user: Implementation::constant("FPSIMD_SME_SF8DP4") },
/// 流式 `SVE` `FP8` 两路点积
//
// hwcap：
// HWCAP2_SME_SF8DP2
//
// hardware：
// 逐核核验：ID_AA64SMFR0_EL1.SF8DP2 为 0b0001；其他编码须按规范确认。
// 读取 SMFR0 前先核验基础 SME，并确认所用流式模式可访问。
//
//
// compiler：
// rustc 列出了 +ssve-fp8dot2，但当前工具链仍报告 unstable feature specified，
// 因此暂不提供可选的 codegen 策略。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
// 必须确认所用 intrinsic/汇编、向量长度假设和函数 ABI；启用指令集不会自动处理跨模式调用或任务切换。
//
//
// kernel：
// 按本项 cfg 独立核验 SMFR0 子能力；复用 SME 的流式模式、流式 VL、ZA 和任务隔离，
// 不能用基础 SME 开关替代子字段检查。
// 另依赖 FPMR 保存与恢复，并检查实际输入 FP8 格式。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 在流式向量模式使用 FP8 两路点积，正确组织两路输入和累加结果，并预设 FPMR。
SmeSf8dp2 => CapabilityDef { id: "features.sme_sf8dp2", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_SME_SF8DP2"), requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SF8DP2"), user: Implementation::constant("FPSIMD_SME_SF8DP2") },
/// `Stage`-1 权限覆盖
//
// hwcap：
// HWCAP2_POE
//
// hardware：
// 逐核核验：ID_AA64MMFR3_EL1.S1POE 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 检查 Stage-1 POE 和访问授权，初始化 TCR2_EL1/CPACR_EL1 对应控制与权限索引，
// 维护 POR_EL0 等覆盖状态并随任务隔离；覆盖权限与基础页表权限须共同解释。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过权限覆盖运行库调整获准的访问范围，遵守 POR_EL0 更新与调用边界约定；
// 不能通过覆盖取得基础映射未授予的权限。
Poe => CapabilityDef { id: "features.poe", status: Status::Unimplemented,
 hwcap: Some("HWCAP2_POE"), requires: &[Capability::Tcr2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("POE"), user: Implementation::constant("POE") },
/// `MTE` 异常的有效 `FAR` 信息
//
// hwcap：
// HWCAP3_MTE_FAR
//
// hardware：
// 逐核核验：ID_AA64PFR2_EL1.MTEFAR 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.mte；仅选择本能力不输出 target-features。
// 若选择静态数据 tagging/编译器插桩，链接布局与运行库需共同适配；纯手动 tagging 无专用修复。
//
//
// kernel：
// 在 MTE 错误处理基础上核验 MTEFAR，根据异常类别及 FAR 有效性规则报告故障地址；
// 避免使用架构仍声明无效的地址字段。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 故障处理接口可利用有效地址定位错误，但不可推定所有异步 tag 错误都提供精确地址。
MteFar => CapabilityDef { id: "features.mte_far", status: Status::Unimplemented,
 hwcap: Some("HWCAP3_MTE_FAR"), requires: &[Capability::Mte], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE_FAR"), user: Implementation::constant("MTE_FAR") },
/// 仅 `store` 的 `MTE` 检查模式
//
// hwcap：
// HWCAP3_MTE_STORE_ONLY
//
// hardware：
// 逐核核验：ID_AA64PFR2_EL1.MTESTOREONLY 为 0b0001；其他编码须按规范确认。
//
//
// compiler：
// 全局代码生成另选 codegen.mte；仅选择本能力不输出 target-features。
// 若选择静态数据 tagging/编译器插桩，链接布局与运行库需共同适配；纯手动 tagging 无专用修复。
//
//
// kernel：
// 核验 MTESTOREONLY 并实现仅写检查的任务控制与异常处理；切换时恢复模式，
// 不能误称读取也受到 tag 保护。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过运行库/内核接口选择只检查写访问的模式；读越界仍可能不报 tag 错误，应按该保证设计诊断。
MteStoreOnly => CapabilityDef { id: "features.mte_store_only", status: Status::Unimplemented,
 hwcap: Some("HWCAP3_MTE_STORE_ONLY"), requires: &[Capability::Mte], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE_STORE_ONLY"), user: Implementation::constant("MTE_STORE_ONLY") },
/// 浮点原子操作
//
// hwcap：
// HWCAP3_LSFE
//
// hardware：
// 逐核核验：ID_AA64ISAR3_EL1.LSFE 为 0b0001；其他编码须按规范确认。
// 同时需要基础 FP/ASIMD 访问授权及其任务上下文支持。
//
//
// compiler：
// LLVM 参考名称为 +lsfe；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
// 用户态指令开关不能复制到普通内核 softfloat 代码；编译器也不会替内核保存扩展状态。
//
//
// kernel：
// 按本项 cfg 在启动时独立核验上述子能力；复用 FPSIMD 的 V0–V31、FPCR/FPSR 保存与恢复，
// 不新增专属任务寄存器。
// 普通内核代码保持 softfloat，本项不为内核启用向量代码生成。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 通过浮点原子操作接口实现共享浮点数据更新，明确访问宽度、对齐、内存序和浮点舍入语义；
// 普通 f32/f64 读写不是原子操作。
Lsfe => CapabilityDef { id: "features.lsfe", status: Status::Unimplemented,
 hwcap: Some("HWCAP3_LSFE"), requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_LSFE"), user: Implementation::constant("FPSIMD_LSFE") },
/// 64 字节原子 `load`/`store`
//
// hwcap：
// HWCAP3_LS64
//
// hardware：
// 逐核核验：ID_AA64ISAR1_EL1.LS64 为 0b0001/0b0010/0b0011/0b0100；其他编码须按规范确认。
// 还须满足互连、设备地址和对齐契约。
//
//
// compiler：
// LLVM 参考名称为 +ls64；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 除 CPU 字段外，验证互连和每段设备内存的 64 字节原子事务支持；配置相关 EL0 访问授权，
// 限制用户映射范围并处理不受支持的访问。
// 只有硬件核验和所述支持齐备后，才可向用户通告本项 HWCAP。
//
//
// user：
// 仅在明确支持且满足对齐的设备地址执行 LD64B/ST64B；HWCAP3_LS64 只表示 CPU 能力，
// 不能用来证明任意内存可作 64 字节原子访问。
Ls64 => CapabilityDef { id: "features.ls64", status: Status::Unimplemented,
 hwcap: Some("HWCAP3_LS64"), requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LS64"), user: Implementation::constant("LS64") },
/// 活动监控计数器
//
// hardware：
// 检查 ID_AA64PFR0_EL1.AMU 的实现等级、可用计数器和固件访问权限；
// 核对低功耗期间的计数语义及 Cortex-A510 2457168 等勘误。
//
//
// compiler：
// LLVM 参考名称为 +am；尚未确认可作为当前 rustc 参数使用，不直接输出。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 初始化并按用途授权 AMU 计数器，建立每 CPU 的采样、溢出和低功耗处理；
// 受勘误影响的常速计数器不能作为可靠测量依据。
//
//
// user：
// 通过内核提供的监控接口取得数据；若允许直接读计数器，仍须有明确授权与迁移语义，
// 不能把计数值当成全局统一时间。
Amu => CapabilityDef { id: "features.amu", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("AMU"), user: Implementation::NONE },
/// `TLBI` 的翻译级别提示
//
// hardware：
// 检查 ID_AA64MMFR2_EL1.TTL，并核对当前页粒度与页表层级；仅有 TLBI 指令支持不代表 TTL 提示可用。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 仅在已知翻译级别时为 TLBI 编码正确的 TTL 提示；无法确定时使用无级别提示的合法形式，
// 覆盖各页粒度和层级。
//
//
// user：
// 应用无需指令开关或初始化；页表失效和跨核同步由内核负责。
Ttl => CapabilityDef { id: "features.ttl", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TTL"), user: Implementation::NONE },
/// `I`/`D` 一致性无需显式 `I`-`cache` `invalidate`
//
// hardware：
// 检查各 CPU 的 CTR_EL0.DIC 及型号勘误；DIC=1 表示特定指令一致性流程可省略显式 I-cache invalidate，
// 并非所有缓存维护均可省略。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 调整生成代码和修改可执行映射后的缓存维护序列，保留所需屏障与跨核同步；
// Neoverse-N1 1542419 等勘误仍须规避。
//
//
// user：
// 生成或修改可执行代码时遵守内核的代码同步接口约定；不能根据本项省略任意设备缓存维护。
CacheDic => CapabilityDef { id: "features.cache_dic", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CACHE_DIC"), user: Implementation::NONE },
/// `I`/`D` 一致性无需显式 `D`-`cache` `clean` 到 `PoU`
//
// hardware：
// 检查 CTR_EL0.IDC；若依据 CLIDR_EL1 推导有效 IDC，须满足架构规定的 LoC/LoUU/LoUIS 条件，
// 并核对所有相关 CPU。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 在数据到指令一致性流程中按有效 IDC 省略不必要的 clean 到 PoU，
// 仍保留 DSB/ISB 和必要 I-cache 操作；DMA 一致性单独处理。
//
//
// user：
// 代码生成器遵守内核提供的缓存同步接口；这项优化不授权应用跳过 DMA clean。
CacheIdc => CapabilityDef { id: "features.cache_idc", status: Status::Implemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CACHE_IDC"), user: Implementation::NONE },
/// 共享翻译条目
//
// hardware：
// 检查 ID_AA64MMFR2_EL1.CnP；同一共享域中的页表内容、ASID 和地址空间身份必须一致，
// 并排除不满足约束的实现。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 在符合共享契约的 TTBR 上设置 CnP，统一地址空间切换和 TLB 维护；处理 NVIDIA Carmel 等实现差异。
//
//
// user：
// 应用不配置 TTBR，也无需额外编译参数；收益来自内核翻译缓存共享策略。
Cnp => CapabilityDef { id: "features.cnp", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CNP"), user: Implementation::NONE },
/// 禁止 `EL0` 对部分地址空间翻译
//
// hardware：
// 检查 ID_AA64MMFR2_EL1.E0PD，核对用户和内核地址空间在 TTBR0/TTBR1 中的布局。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置 TCR_EL1.E0PD0/E0PD1 限制 EL0 对指定地址区间的翻译；检查异常语义与入口映射，
// 不把它直接等同于全部 KPTI 缓解。
//
//
// user：
// 用户只可访问内核允许的映射，不需要设置额外指令参数。
E0pd => CapabilityDef { id: "features.e0pd", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("E0PD"), user: Implementation::NONE },
/// 增强 `PAN`
//
// hardware：
// 检查 ID_AA64MMFR1_EL1.PAN 是否达到 PAN3/EPAN 等级；基础 PAN 存在并不证明增强的执行权限约束存在。
//
//
// compiler：
// 全局代码生成另选 codegen.pan；仅选择本能力不输出 target-features。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 在基础 PAN 机制上配置增强控制，审计用户内存临时访问、异常入口及恢复序列；
// +pan 不能替代 EPAN 控制位初始化。
//
//
// user：
// 应用无需直接设置 PAN；内核访问用户映射时必须遵守增强权限检查。
Epan => CapabilityDef { id: "features.epan", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::Pan], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("EPAN"), user: Implementation::NONE },
/// 特权态访问用户映射保护
//
// hardware：
// 检查 ID_AA64MMFR1_EL1.PAN 的基础支持；若选用软件模拟 PAN，应作为另一项实现策略处理，
// 不能冒充本硬件能力。
//
//
// compiler：
// 全局代码生成另选 codegen.pan；仅选择本能力不输出 target-features。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 初始化 PSTATE.PAN 与 SCTLR_EL1.SPAN 等控制，确保用户复制路径只在受控范围临时授权，
// 正常及异常返回均恢复保护。
//
//
// user：
// 普通用户程序不操作 PAN，也无需本项编译器参数；合法系统调用访问由内核负责。
Pan => CapabilityDef { id: "features.pan", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("PAN"), user: Implementation::NONE },
/// `GICv3` `CPU` `interface`
//
// hardware：
// 核验 ID_AA64PFR0_EL1.GIC、实际 GICD/GICR 实现及固件对系统寄存器 CPU interface 的授权。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置 ICC_SRE_EL1 和 ICC_* 接口，落实优先级、EOI、SGI、Redistributor 与跨核路由，
// 并应用对应 GIC/SoC 勘误。
//
//
// user：
// 通过内核的中断或驱动接口使用设备；普通用户态不直接访问 ICC_* 特权寄存器。
Gicv3 => CapabilityDef { id: "features.gicv3", status: Status::Implemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GICV3"), user: Implementation::NONE },
/// `GICv5` `CPU` `interface`
//
// hardware：
// 检查 ID_AA64PFR2_EL1.GCIE、实际 GICv5 控制器和板级连接及固件授权；CPU 字段不能替代设备探测。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 实现 GICv5 对应的配置、路由、同步与中断完成协议，并以实际硬件验证；不能只替换 GICv3 的型号判断。
//
//
// user：
// 应用通过内核中断接口工作，无本项用户指令开关。
Gicv5 => CapabilityDef { id: "features.gicv5", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GICV5"), user: Implementation::NONE },
/// 用 `GIC` 优先级屏蔽中断
//
// hardware：
// 检查 GIC 优先级屏蔽寄存器的有效位、安全状态映射和 CPU interface 权限；这是一种内核中断策略，
// 不是独立 ISA。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 使用 ICC_PMR_EL1 管理屏蔽级别，在嵌套异常和返回时恢复；
// 明确与 DAIF 的配合以及伪 NMI 允许的上下文。
//
//
// user：
// 用户无需配置；该策略影响中断延迟及内核可抢占区间。
GicPrioMasking => CapabilityDef { id: "features.gic_prio_masking", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::Gicv3], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GIC_PRIO_MASKING"), user: Implementation::NONE },
/// `GIC` 优先级变化后的同步优化
//
// hardware：
// 在启用 GIC 优先级屏蔽后检查 ICC_CTLR_EL1.PMHE=0 及具体同步保证；
// 未授权接口时不能为探测本项贸然访问寄存器。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 仅在 PMR 同步条件成立时省略不必要的强同步，保留架构要求的屏障；验证中断屏蔽生效时刻和嵌套路径。
//
//
// user：
// 用户无需配置；由内核在保持中断语义的前提下减少屏障开销。
GicRelaxedSync => CapabilityDef { id: "features.gic_relaxed_sync", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::GicPrioMasking], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GIC_RELAXED_SYNC"), user: Implementation::NONE },
/// 52 位地址及新页表编码
//
// hardware：
// 按所选 4 KiB/16 KiB 页粒度检查 ID_AA64MMFR0_EL1.TGran4/TGran16 的 LPA2 编码，
// 同时核验物理地址宽度。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置 TCR_EL1.DS 和相应翻译参数，重写 Stage-1 描述符地址编码、页表层级及 TLBI 参数；
// 共享性字段位置变化也须处理。
//
//
// user：
// 用户通过内核映射接口使用地址空间，无本项指令开关；指针及系统调用中的地址必须符合选定布局。
Lpa2 => CapabilityDef { id: "features.lpa2", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LPA2"), user: Implementation::NONE },
/// 52 位虚拟地址
//
// hardware：
// 64 KiB 粒度检查 ID_AA64MMFR2_EL1.VARange 的 52 位能力；
// 4 KiB/16 KiB 粒度须结合 LPA2 和对应 TGran 字段，不能统一依赖一种路径。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 固定 VA 位宽与页粒度，调整页表层级、规范地址检查、地址掩码及内核/用户边界；
// 地址布局参数仍须在板级定义。
//
//
// user：
// 运行库、分配器和序列化地址的代码须支持实际 VA 范围；不能假定所有高 16 位始终可作标签。
Va52 => CapabilityDef { id: "features.va52", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[Parameter::VaBits, Parameter::PageSize, Parameter::TranslationMode], parameters_pending: false, kernel: Implementation::constant("VA52"), user: Implementation::NONE },
/// 带状态返回的 64 字节 `store`
//
// hardware：
// 逐核检查 ID_AA64ISAR1_EL1.LS64 达到 LS64_V 等级（0b0010，或包含它的 LS64_ACCDATA=0b0011、
// LS64WB=0b0100），再核验互连、目标设备和访问权限。
//
//
// compiler：
// LLVM 参考名称为 +ls64；尚未确认可作为当前 rustc 参数使用，不直接输出。
// user.cfg 只选择运行库实现或使用契约，不让编译器自动认识新指令；手写汇编仍须单独核验编码、
// 操作数和调用约定。
//
//
// kernel：
// 检查 LS64_V 子等级，并验证设备协议及状态返回语义；配置 ST64BV 的访问权限，
// 不能仅凭基础 LS64 放行所有设备地址。
//
//
// user：
// 在板级明确支持的设备地址用 ST64BV 读取事务状态，按协议处理失败且限制重试次数；
// 无 HWCAP 通告可替代每个设备地址的能力契约。
Ls64V => CapabilityDef { id: "features.ls64_v", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::Ls64], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LS64_V"), user: Implementation::constant("LS64_V") },
/// 可放宽 `BBM` 且不产生 `TLB` `conflict` `abort`
//
// hardware：
// 检查 ID_AA64MMFR2_EL1.BBM 并结合 CPU 实现保证；
// 能放宽 break-before-make 与不会产生 TLB conflict abort 是两个条件。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 只对硬件明确允许的描述符变化放宽 BBM，仍执行需要的 TLB 无效化、屏障与并发页表同步。
//
//
// user：
// 应用不修改页表，无需本项指令或 cfg；不能据此假定任意映射变化都无同步开销。
Bbml2Noabort => CapabilityDef { id: "features.bbml2_noabort", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("BBML2_NOABORT"), user: Implementation::NONE },
/// `CPU` 性能计数器
//
// hardware：
// 检查 ID_AA64DFR0_EL1.PMUVer、实际计数器数目和宽度、固件访问限制及溢出中断连接。
//
//
// compiler：
// 全局代码生成另选 codegen.pmuv3；仅选择本能力不输出 target-features。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置事件、计数器和溢出中断；明确按 CPU 或按任务计数的归属、迁移及访问策略，
// 防止不同任务测量状态串扰。
//
//
// user：
// 通过内核性能监控接口使用计数器；只有明确授权才可直接读取，单次计数器读值不是完整性能剖析结果。
Pmuv3 => CapabilityDef { id: "features.pmuv3", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("PMUV3"), user: Implementation::NONE },
/// `Stage`-1 权限间接表
//
// hardware：
// 检查 ID_AA64MMFR3_EL1.S1PIE 与 TCR2 支持，核对页表格式和权限索引组合。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 初始化 PIR_EL1/PIRE0_EL1 并配置 TCR2_EL1，编码对应权限索引；重写权限合成和检查逻辑，
// 不能沿用旧 AP/PXN/UXN 的含义。
//
//
// user：
// 应用使用常规内存权限接口，由内核将权限请求映射到选定页表格式。
S1pie => CapabilityDef { id: "features.s1pie", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::Tcr2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("S1PIE"), user: Implementation::NONE },
/// 第二组系统控制寄存器
//
// hardware：
// 检查 ID_AA64MMFR3_EL1.SCTLRX；寄存器存在不代表其中每个功能位均实现。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 建立 SCTLR2_EL1 的合法初值，按所选子功能设置控制位并完成同步；不继承固件留下的未知位值。
//
//
// user：
// 用户不能直接配置 SCTLR2_EL1，无本项用户编译参数。
Sctlr2 => CapabilityDef { id: "features.sctlr2", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("SCTLR2"), user: Implementation::NONE },
/// 可靠性、可用性与维护扩展
//
// hardware：
// 检查 ID_AA64PFR0_EL1.RAS、实际错误记录资源和固件所有权；
// CPU 错误架构与具体内存/设备错误源需分别核验。
//
//
// compiler：
// 全局代码生成另选 codegen.ras；仅选择本能力不输出 target-features。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 读取并清理错误记录，处理 SError 和同步错误，区分可恢复与不可恢复情形并与固件协调；
// 错误路径必须有明确终止策略。
//
//
// user：
// 应用不直接管理特权错误记录；可恢复错误如何上报由内核接口定义。
Ras => CapabilityDef { id: "features.ras", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RAS"), user: Implementation::NONE },
/// `RAS` 1.1 细分语义
//
// hardware：
// 检查 ID_AA64PFR0_EL1.RAS 的 V1P1 等级，或 RAS 基础等级加 ID_AA64PFR1_EL1.RAS_frac 的 1.1 扩展；
// 不能只看基础 RAS 位。
//
//
// compiler：
// 全局代码生成另选 codegen.ras；仅选择本能力不输出 target-features。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 在基础 RAS 处理上解释 1.1 的记录和状态语义，验证清除、错误归属及恢复流程；
// +ras 不足以证明这些硬件语义。
//
//
// user：
// 应用无需独立编译开关，错误处理依赖内核的 RAS 策略。
Rasv1p1 => CapabilityDef { id: "features.rasv1p1", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::Ras], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RASV1P1"), user: Implementation::NONE },
/// 第二组翻译控制寄存器
//
// hardware：
// 检查 ID_AA64MMFR3_EL1.TCRX；使用寄存器内的每个子功能前仍须核验其独立能力位。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 在使用 S1PIE、S1POE、HAFT 等功能前初始化 TCR2_EL1；
// 由各已选子功能决定合法位值及与 TCR 的配置顺序。
//
//
// user：
// 用户不直接配置翻译控制寄存器，无本项指令开关。
Tcr2 => CapabilityDef { id: "features.tcr2", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TCR2"), user: Implementation::NONE },
/// 控制 `EL0` 实现定义访问的陷入
//
// hardware：
// 检查 ID_AA64MMFR1_EL1.TIDCP1 及固件陷入路由；只能按架构规定控制相关的实现定义访问。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置 SCTLR_EL1.TIDCP 等控制位，处理 EL0 实现定义指令和寄存器访问产生的异常，
// 明确允许列表与拒绝策略。
//
//
// user：
// 用户不可假设实现定义访问总能执行；被拒绝的访问按内核异常策略处理。
Tidcp1 => CapabilityDef { id: "features.tidcp1", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TIDCP1"), user: Implementation::NONE },
/// 范围 `TLB` 无效化
//
// hardware：
// 检查 ID_AA64ISAR0_EL1.TLB 的 RANGE 等级，并核对页粒度和所用 TLBI 形式。
//
//
// compiler：
// LLVM 参考名称为 +tlb-rmi；尚未确认可作为当前 rustc 参数使用，不直接输出。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 按 ASID、起始地址、SCALE、NUM 和粒度编码范围；超出单条覆盖能力时分段，
// 完成跨核 shootdown 并应用重复 TLBI 等勘误。
//
//
// user：
// 应用通过内核映射接口触发失效，无权直接执行 TLBI。
TlbRange => CapabilityDef { id: "features.tlb_range", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TLB_RANGE"), user: Implementation::NONE },
/// 硬件更新 `table` `descriptor` 访问位
//
// hardware：
// 检查 ID_AA64MMFR1_EL1.HAFDBS 的 HAFT 等级，以及 TCR2 和基础硬件访问位支持。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置 TCR2_EL1.HAFT，管理 table descriptor 的访问位；并发修改页表时不能覆盖硬件更新，
// 清除与失效操作遵循顺序要求。
//
//
// user：
// 用户不操作页表访问位；内核可据此调整访问统计及回收策略。
Haft => CapabilityDef { id: "features.haft", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::HwAf, Capability::Tcr2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("HAFT"), user: Implementation::NONE },
/// 硬件脏位更新（`HD`/`DBM`），与硬件访问位 `HA` 分开选择
//
// hardware：
// 检查 ID_AA64MMFR1_EL1.HAFDBS 的 DBM 等级和 CPU 修订，特别核验 1024718、
// 2051678 及未声明 HAFDBS 类勘误。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 配置合法的 TCR.HA/HD 组合和 PTE.DBM/AP，处理写保护、COW 及脏页追踪；
// 软件更新不得丢失硬件并发更新，关闭 DBM 不意味着关闭 AF。
//
//
// user：
// 用户写内存时不需要额外指令；写保护和 COW 语义由内核保持。
HwDbm => CapabilityDef { id: "features.hw_dbm", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::HwAf], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("HW_DBM"), user: Implementation::NONE },
/// 缓存行大小、索引类型与异构差异
//
// hardware：
// 逐核读取 CTR_EL0、CLIDR_EL1 及所需 CCSIDR_EL1 信息，核验缓存行、索引和别名条件；
// IminLine/DminLine 的字节数为 4 << 字段值。
// 共同扫描步长不能超过任一相关 CPU 的有效维护粒度；
// 软件防伪共享与非一致 DMA 对齐须分别按缓存/互连路径确定。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 使用两个维护步长参数扫描 I/D 缓存范围，处理首尾部分行及别名；不能简单取异构 CPU 的最大行宽。
// IDC/DIC 优化与缓存勘误沿用对应 features/errata 条目，
// DMA 对齐另由实际设备要求 dma-cache-alignment-bytes。
// 较小步长会增加维护次数；参数在初始化时核验，正常维护路径不重新解析板级配置。
//
//
// user：
// 运行库和用户态驱动须获得一致的缓存维护与对齐约定，不能根据编译器默认 cache line 大小推断硬件。
CacheGeometry => CapabilityDef { id: "features.cache_geometry", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[Parameter::IcacheMaintenanceStepBytes, Parameter::DcacheMaintenanceStepBytes], parameters_pending: false, kernel: Implementation::constant("CACHE_GEOMETRY"), user: Implementation::NONE },
/// 内存分区与监控
//
// hardware：
// 核验 ID_AA64PFR0_EL1.MPAM/相关版本字段、内存系统 MSC、资源监控能力及固件所有权；
// CPU 支持不代表 MSC 可用。
//
//
// compiler：
// LLVM 参考名称为 +mpam；尚未确认可作为当前 rustc 参数使用，不直接输出。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 初始化 CPU 的 PARTID/PMG 和 MSC 分区/监控策略，维护任务切换时的标识；
// 分区粒度与共享资源争用必须按硬件评估。
//
//
// user：
// 通过内核提供的资源分配接口申请策略，普通用户程序不直接写 MPAM 特权寄存器。
Mpam => CapabilityDef { id: "features.mpam", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MPAM"), user: Implementation::NONE },
/// `EL0` 运行时隔离内核映射
//
// hardware：
// 这是页表隔离策略，不存在直接表示“支持 KPTI”的 CPU 特性位；核验地址空间布局、
// ASID 预算及需缓解的 CPU 行为。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
// 入口 trampoline 的段布局、地址与保留规则。
//
//
// kernel：
// 建立入口 trampoline、内核/用户页表切换、ASID 配对及 TLB 同步规则，
// 保证中断和异常入口在切换前可达；测量系统调用和中断额外延迟。
//
//
// user：
// 应用不需要编译器开关，不能依赖用户态运行时仍能映射或访问内核地址。
Kpti => CapabilityDef { id: "features.kpti", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("KPTI"), user: Implementation::NONE },
/// 硬件访问位更新（`TCR.HA`）
//
// hardware：
// 检查 ID_AA64MMFR1_EL1.HAFDBS 的硬件 AF 支持，核验描述符格式、CPU 勘误与固件状态；
// DBM 是另一个选择。
//
//
// compiler：
// 本项没有已确认需要输出的独立 target-feature；通过 cfg 选择检测、控制或手写实现。
// 内核 cfg 选择检测及初始化；用户态无需为此项追加编译参数。
//
//
// kernel：
// 设置 TCR_EL1.HA，管理 AF 初值、清除与并发更新，在页表和 TLB 操作中保持正确顺序；
// 不支持时须选用软件访问位方案。
//
//
// user：
// 用户访问页时无需额外指令，访问统计和页故障策略由内核处理。
HwAf => CapabilityDef { id: "features.hw_af", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("HW_AF"), user: Implementation::NONE },
/// `HAFDBS` 报未实现，但 `TCR` 的 `HA`/`HD` 不遵守 `RES0`；
/// 隐藏实现还可能在 `PTE` 失效后更新 `A`/`D`，需要 `EL1` 明确清零并核验固件契约。
//
// affected：
// AmpereOne / AmpereOne A；AC03_CPU_38、AC04_CPU_10；Linux 匹配全部修订。
//
// kernel：
// 每个 CPU 初始化时显式清除 TCR_EL1.HA/HD，禁止继承固件遗留的硬件 A/D 更新状态。
// 页表访问标志和脏位使用软件维护；额外缺页及写保护处理的代价计入内存管理路径。
ErratumAmpereErratumAc03Cpu38 => CapabilityDef { id: "errata.ampere_erratum_ac03_cpu_38", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[Capability::HwAf, Capability::HwDbm], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_AMPERE_AC03_CPU_38"), user: Implementation::NONE },
/// 写事务等待接收读数据，而 `CPU` 又因无法接收写而停止读通道，形成循环等待并死锁。
//
// affected：
// Cortex-A53 r0p0–r0p2，带 L2、AMBA 4 ACE/AXI 主接口。
//
// kernel：
// 将受影响的 D-cache clean 替换为 clean+invalidate，覆盖 DMA 交接和可执行代码缓存维护入口。
// 保留相应屏障及脏数据所有权规则；对 EL0 可执行的 clean 操作须采用受控陷入与修复，
// 避免绕过内核序列。
// 额外失效增加缓存回填与维护延迟，代价随维护区域增长。
//
//
// user：
// 用户缓存维护通过内核提供的规避接口；直接执行 DC clean 时依赖内核的陷入处理。
// 不需要全局 target-feature；用户库不能自行省略原有排序要求。
Erratum826319 => CapabilityDef { id: "errata.826319", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_826319"), user: Implementation::NONE },
/// `clean` 行驱逐与同地址事务重叠，互连重排后可能破坏数据。
//
// affected：
// Cortex-A53 r0p0–r0p2，带 L2、AMBA 5 CHI 主接口。
//
// kernel：
// 将受影响的 D-cache clean 替换为 clean+invalidate，覆盖 DMA 交接和可执行代码缓存维护入口。
// 保留相应屏障及脏数据所有权规则；对 EL0 可执行的 clean 操作须采用受控陷入与修复，
// 避免绕过内核序列。
// 额外失效增加缓存回填与维护延迟，代价随维护区域增长。
//
//
// user：
// 用户缓存维护通过内核提供的规避接口；直接执行 DC clean 时依赖内核的陷入处理。
// 不需要全局 target-feature；用户库不能自行省略原有排序要求。
Erratum827319 => CapabilityDef { id: "errata.827319", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_827319"), user: Implementation::NONE },
/// `store`/写预取与其他 `cluster` 同地址缓存维护并发，
/// `CleanShared` 后的干净行可能仍被错误标为 `dirty`。
//
// affected：
// Cortex-A53 r0p0–r0p2，连接一致性互连。
//
// kernel：
// 将受影响的 D-cache clean 替换为 clean+invalidate，覆盖 DMA 交接和可执行代码缓存维护入口。
// 保留相应屏障及脏数据所有权规则；对 EL0 可执行的 clean 操作须采用受控陷入与修复，
// 避免绕过内核序列。
// 额外失效增加缓存回填与维护延迟，代价随维护区域增长。
//
//
// user：
// 用户缓存维护通过内核提供的规避接口；直接执行 DC clean 时依赖内核的陷入处理。
// 不需要全局 target-feature；用户库不能自行省略原有排序要求。
Erratum824069 => CapabilityDef { id: "errata.824069", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_824069"), user: Implementation::NONE },
/// `load`/`store`-`exclusive` 序列与其他 `cluster` 同地址缓存维护并发，可能破坏数据。
//
// affected：
// Cortex-A53 r0p0–r0p1，带 L2、连接一致性互连。
//
// kernel：
// 将受影响的 D-cache clean 替换为 clean+invalidate，覆盖 DMA 交接和可执行代码缓存维护入口。
// 保留相应屏障及脏数据所有权规则；对 EL0 可执行的 clean 操作须采用受控陷入与修复，
// 避免绕过内核序列。
// 额外失效增加缓存回填与维护延迟，代价随维护区域增长。
//
//
// user：
// 用户缓存维护通过内核提供的规避接口；直接执行 DC clean 时依赖内核的陷入处理。
// 不需要全局 target-feature；用户库不能自行省略原有排序要求。
Erratum819472 => CapabilityDef { id: "errata.819472", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_819472"), user: Implementation::NONE },
/// 对 `Write`-`Back` 内存的 `exclusive` 访问与 `Device` `load` 混合时可能死锁。
//
// affected：
// Cortex-A57 r0p0–r1p2。
//
// compiler：
// target-cpu 或普通指令扩展开关不会自动修复所有 MMIO 读取，必须修改访问封装及手写汇编。
//
//
// kernel：
// 将 Device MMIO 读取集中到带规避的 acquire-load 序列，覆盖全部访问宽度及驱动内联汇编。
// 保留设备协议要求的屏障；更强的访问排序会增加 MMIO 延迟。
//
//
// user：
// 用户态驱动直接读取 Device MMIO 时采用同样的 acquire-load 规避序列。
// 普通 volatile load 不足以替代；不访问 MMIO 的普通应用无需额外操作。
Erratum832075 => CapabilityDef { id: "errata.832075", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_832075"), user: Implementation::constant("ERRATUM_832075") },
/// 特定 `ADRP` 指令序列可能计算出错误地址；必须在最终布局确定后由链接器扫描并修复。
//
// affected：
// Cortex-A53 r0p0–r0p4；r0p4 且 REVIDR bit8 已标明修复者例外。Brahma-B53 r0p0。
//
// compiler：
// ld.lld/GNU ld 对应 --fix-cortex-a53-843419；通过 cc 驱动链接时使用 -Wl,--fix-cortex-a53-843419。
// 构建入口核验实际链接器支持，并与目标内置参数去重；当前 aarch64-unknown-none 已带此修复，
// softfloat 目标未带。
// 修复以最终指令布局为依据；无需为相同功能额外定义内核 cfg。
//
//
// kernel：
// 内核最终 ELF 必须应用 ADRP 链接修复，覆盖启动代码与参与链接的库。
// 链接脚本须容纳修复跳板，并通过最终反汇编核对；跳板可能增加代码体积和分支开销。
//
//
// user：
// 每个用户最终 ELF 同样应用链接修复；仅修复内核不能保护用户程序。
// 预先链接好的 ELF 必须独立核验，不能由外层镜像链接自动补救。
Erratum843419 => CapabilityDef { id: "errata.843419", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation { constant: None, target_features: &[], linker_fixes: &["cortex-a53-843419"] }, user: Implementation { constant: None, target_features: &[], linker_fixes: &["cortex-a53-843419"] } },
/// 不经过 `break`-`before`-`make` 更新 `DBM`/`AP` 时，硬件 `dirty` 更新可能使用错误状态。
//
// affected：
// Cortex-A55 全部修订；Linux 还匹配 Kryo4xx Silver rdpe（对应 A55 r1p0）。
//
// kernel：
// 关闭 TCR_EL1.HD 及相关硬件 DBM 更新路径，不继承固件设置。
// 页表脏位、写保护和 COW 使用软件处理；可能增加写入缺页与处理延迟。
// 硬件 AF 与硬件 dirty 更新分别判断，本项不自动禁用 AF。
Erratum1024718 => CapabilityDef { id: "errata.1024718", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[Capability::HwDbm], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1024718"), user: Implementation::NONE },
/// Cortex-A55 的地址翻译勘误。
//
// affected：
// Linux 7.0 匹配 Cortex-A55 r0p0 至 r2p0；RK3588 的 TF-A 也显式启用该勘误的规避。
//
// kernel：
// 分别核验固件和内核管辖的翻译路径。只有启动固件和实际异常级的规避契约均得到验证，
// 才能允许构建。
Erratum1530923 => CapabilityDef { id: "errata.1530923", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 一个核执行 `BBM`、另一核仍访问同一页时，`TLBI` 完成不保证旧访问完成，可能写入已经解除映射的页。
//
// affected：
// Cortex-A55，Linux 匹配全部修订。
//
// kernel：
// 在受影响的失效序列中执行规定的重复 TLBI 与 DSB；将规避集中到 TLB 维护接口。
// 逐一核对本地、广播、范围失效、解除映射和权限改变的适用序列；不能只修改单个 unmap 调用。
// 重复失效及完成屏障增加页表更新和跨核 TLB 同步延迟。
Erratum2441007 => CapabilityDef { id: "errata.2441007", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2441007"), user: Implementation::NONE },
/// 改映射时 `TLBI`+`DSB` 可能早于旧翻译的读被其他观察者看到而完成，
/// 造成 `read`-`after`-`read` 顺序违反。
//
// affected：
// Cortex-A76 r0p0–r3p0；Kryo4xx Gold rcpe–rfpe 对应这些修订。
//
// kernel：
// 在受影响的失效序列中执行规定的重复 TLBI 与 DSB；将规避集中到 TLB 维护接口。
// 逐一核对本地、广播、范围失效、解除映射和权限改变的适用序列；不能只修改单个 unmap 调用。
// 重复失效及完成屏障增加页表更新和跨核 TLB 同步延迟。
Erratum1286807 => CapabilityDef { id: "errata.1286807", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1286807"), user: Implementation::NONE },
/// 单步 `SVC` 后在处理器中关闭单步，可能阻止后续中断识别；`EL1` 调试的具体触发条件仍需核验。
//
// affected：
// Cortex-A76 r0p0–r3p1；Kryo4xx Gold rcpe–rfpf。
// Linux 仅在 is_kernel_in_hyp_mode() 为真时启用此规避；纯 EL1 下的适用性仍需厂商勘误资料确认。
//
//
// kernel：
// 先确认 Moana 纯 EL1 运行及单步调试是否满足触发条件，再定义对应规避 cfg。
// 参考实现通过 SVC 路径的辅助单步异常恢复中断识别，并保存/恢复调试状态；不能直接搬入 EL1。
// 适用性与完整序列未确认前，本条不能作为已支持该 CPU 调试路径的依据。
Erratum1463225 => CapabilityDef { id: "errata.1463225", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 跨核修改代码后可能执行旧指令。必须避免用户依据 `DIC` 省略所需缓存维护，
/// 单纯修改内核 `flush` 路径不足。
//
// affected：
// Neoverse-N1；Linux 匹配全部修订且 CTR_EL0.DIC=1，并依赖固件配套。
//
// kernel：
// 不依赖 CTR_EL0.DIC 省略跨核代码修改后的缓存维护，统一实现完整的代码同步接口。
// 控制用户直接读取 CTR 的路径及其可见 DIC 值，防止用户据原始值省略维护；核验固件配套修复。
// 额外缓存维护增加代码加载、修改与跨核同步的成本。
//
//
// user：
// 用户代码加载器、运行时及手写缓存维护代码不得依赖 DIC 跳过规避。
// 通过系统代码同步接口完成必要维护；仅修改内核 flush 实现不能覆盖用户自带的维护序列。
Erratum1542419 => CapabilityDef { id: "errata.1542419", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[Capability::CacheDic], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1542419"), user: Implementation::constant("ERRATUM_1542419") },
/// `Non`-`cacheable`/`Device` `load`、`exclusive` 与 `PAR_EL1` 访问相互作用可能死锁；
/// 软件部分要求 `PAR` 读前后 `DMB` `SY`。
//
// affected：
// Cortex-A77 r0p0–r1p0，必须同时具备固件修复。
//
// kernel：
// 每次读取 PAR_EL1 前后执行 DMB SY，集中封装并审计所有直接寄存器读取。
// 必须同时确认固件修复；仅增加 EL1 屏障不能宣称完整修复。额外全系统屏障增加地址转换查询延迟。
Erratum1508412 => CapabilityDef { id: "errata.1508412", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1508412"), user: Implementation::NONE },
/// 硬件更新页表脏位时可能不遵守架构排序规则，必须禁用受影响的 `HD`/`DBM`。
//
// affected：
// Cortex-A510 r0p0–r0p2。
//
// kernel：
// 关闭 TCR_EL1.HD 及相关硬件 DBM 更新路径，不继承固件设置。
// 页表脏位、写保护和 COW 使用软件处理；可能增加写入缺页与处理延迟。
// 硬件 AF 与硬件 dirty 更新分别判断，本项不自动禁用 AF。
Erratum2051678 => CapabilityDef { id: "errata.2051678", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[Capability::HwDbm], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2051678"), user: Implementation::NONE },
/// 共享 `NEON` 资源时 `BF16` 计算可能出错。禁止受影响的代码生成及手写指令，
/// 仅隐藏用户能力位不能阻止执行。
//
// affected：
// Cortex-A510 r0p0–r1p1；r1p1 且 REVIDR bit25 标明修复者例外。
// 问题涉及共享 NEON 资源时的 BFMMLA；共享方式不能靠通用 ID 寄存器可靠判定，因此保守禁用 BF16。
//
//
// compiler：
// -bf16 是必须满足的限制，不是可选优化策略；
// 与 +bf16 或隐含启用 BF16 的 target-cpu/扩展组合冲突时拒绝构建。
// 还须检查依赖 BF16/SVE BF16 的增强能力；不能依赖参数先后顺序静默覆盖冲突。
//
//
// kernel：
// 不使用有问题的 BF16 指令，不向用户通告 BF16/SVE BF16 可用。
// 约束包括受控向量汇编、独立编译代码及预编译库；
// 普通 softfloat 内核同样不得被其他配置重新引入 BF16。
// 使用不依赖 BF16 的计算路径；仅清除 HWCAP 不会阻止用户自行执行指令。
//
//
// user：
// 所有用户目标代码禁止受影响的 BF16 指令，包括 intrinsic、函数级扩展和手写汇编。
// 全局 -bf16 只限制编译器生成，不能修复已有机器码或阻止任意汇编；预编译输入须单独核验。
Erratum2658417 => CapabilityDef { id: "errata.2658417", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[Capability::Bf16, Capability::Svebf16], parameters: &[], parameters_pending: false, kernel: Implementation { constant: Some("ERRATUM_2658417"), target_features: &["-bf16"], linker_fixes: &[] }, user: Implementation { constant: Some("ERRATUM_2658417"), target_features: &["-bf16"], linker_fixes: &[] } },
/// 并发页表更新与内存访问期间，`TLBI` 完成与旧访问完成的顺序存在缺陷。
//
// affected：
// Cortex-A510 r0p0–r1p1，r1p2 起修复。
//
// kernel：
// 在受影响的失效序列中执行规定的重复 TLBI 与 DSB；将规避集中到 TLB 维护接口。
// 逐一核对本地、广播、范围失效、解除映射和权限改变的适用序列；不能只修改单个 unmap 调用。
// 重复失效及完成屏障增加页表更新和跨核 TLB 同步延迟。
Erratum2441009 => CapabilityDef { id: "errata.2441009", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2441009"), user: Implementation::NONE },
/// `AMU` 常速计数器可能错误递增，用它估算频率或调度容量会得到错误结果。
//
// affected：
// Cortex-A510 r0p0–r1p1。
//
// kernel：
// 不把受影响的 AMU 常速计数器用于频率估算或调度容量，相关接口报告不可用。
// 若开放用户 AMU 访问，也须约束该计数器的使用；其他计数器单独评估，不一并视为损坏。
//
//
// user：
// 用户监测工具不得依赖该常速计数器计算频率；采用内核提供的有效计时/统计接口。
Erratum2457168 => CapabilityDef { id: "errata.2457168", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2457168"), user: Implementation::NONE },
/// 执行权限更新与取指并发时，异常报告的 `ESR`/`FAR` 可能损坏，须采用更严格的 `BBM`/`TLBI` 流程。
//
// affected：
// Cortex-A715，Linux 匹配全部修订。
//
// kernel：
// 对受影响的用户执行权限改变执行严格 break-before-make 及所需 TLBI/屏障。
// 覆盖映射创建、权限切换、页/块转换等相关路径，不能仅修改普通 mprotect 入口。
// 额外失效与同步增加映射更新成本，短暂无效的页表状态也须纳入并发访问设计。
Erratum2645198 => CapabilityDef { id: "errata.2645198", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2645198"), user: Implementation::NONE },
/// 推测的非特权 `load` 可能使用特权翻译，泄漏特权数据；需覆盖每条返回 `EL0` 的路径。
//
// affected：
// Cortex-A520 r0p0–r0p1。
//
// kernel：
// 在规定的 EL0 返回序列中执行 TLBI 及同步屏障，覆盖系统调用、中断和异常返回。
// 规避集中在共同的返回入口，避免遗漏或重复维护；每次返回均会增加延迟及后续 TLB 回填开销。
Erratum2966298 => CapabilityDef { id: "errata.2966298", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2966298"), user: Implementation::NONE },
/// 推测非特权 `load` 的权限/翻译行为可能泄漏内核数据；采用受影响 `CPU` 要求的 `EL0` 返回规避。
//
// affected：
// Cortex-A510，Linux 匹配全部修订。
//
// kernel：
// 在规定的 EL0 返回序列中执行 TLBI 及同步屏障，覆盖系统调用、中断和异常返回。
// 规避集中在共同的返回入口，避免遗漏或重复维护；每次返回均会增加延迟及后续 TLB 回填开销。
Erratum3117295 => CapabilityDef { id: "errata.3117295", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_3117295"), user: Implementation::NONE },
/// `MSR` `SSBS` 不完全自同步，紧随其后的指令可能仍受旧推测状态影响；
/// 必须在要求位置加 `SB` 或 `ISB`。
//
// affected：
// 以下 CPU 在参考匹配中均覆盖全部修订；型号后的编号是同类问题在对应产品上的勘误号：
// Cortex-A76 3324349、A77 3324348、A78 3324344、A78C 3324346/3324347；
// A710 3324338、A715 3456084、A720 3456091、A725 3456106；
// Cortex-X1 3324344、X1C 3324346、X2 3324338、X3 3324335、X4 3194386、X925 3324334；
// Neoverse-N1 3324349、N2 3324339、N3 3456111、V1 3324341、V2 3324336、V3/V3AE 3312417；
// Microsoft Azure Cobalt 100 3324339。参考匹配还包含 Cortex-A720AE，其独立编号尚未确认。
//
//
// kernel：
// 修改 SSBS 后执行要求的上下文同步；基线方案使用 ISB，避免额外要求 SB 指令支持。
// 核对上下文切换、异常返回及缓解设置接口；不得向用户承诺单独 MSR SSBS 即可可靠完成状态改变。
// 用户可直接操作 SSBS 时还须满足用户侧序列约束；隐藏能力通告本身不会禁止原始指令。
//
//
// user：
// 用户直接修改 SSBS 的受控实现须在 MSR 后执行 ISB；函数库和内联汇编均须审计。
// 通过内核接口设置策略时由内核完成对应同步；不能仅靠全局 target-feature 自动补齐屏障。
Erratum3194386 => CapabilityDef { id: "errata.3194386", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_3194386"), user: Implementation::constant("ERRATUM_3194386") },
/// `CMO` 可能在非一致代理可见之前报告完成，设备交接可能看到旧数据或丢失更新。
//
// affected：
// Arm SI L1 系统互连及非一致 DMA 代理；不是仅凭 CPU MIDR 判定。
//
// kernel：
// 在向非一致 DMA 代理交接前，对相应区域执行要求的第二轮 CMO 与完成屏障。
// 统一 DMA 所有权交接接口；维护工作随区域大小增长，须纳入设备传输准备与完成的延迟预算。
Erratum4311569 => CapabilityDef { id: "errata.4311569", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_4311569"), user: Implementation::NONE },
/// 22375 限制 `ITS` 表只能采用 8 `MiB` 尺寸；24313 要忽略硬件报告的 `memory` `access` `type`。
/// 相信通用 `TYPER`/`BASER` 字段会配置出不受支持的表。
//
// affected：
// ThunderX ITS；按 ITS IIDR 及平台确认，涉及 22375/24313 两个编号。
//
// kernel：
// 分别落实 #22375 的 DeviceID/设备表 20 位/8 MiB 约束和 #24313 的 BASER nCnB 属性。
// 不能只缩小表尺寸而继续采用硬件报告的缓存属性；表内存预先规划，避免中断路径临时分配。
ErratumCaviumErratum22375 => CapabilityDef { id: "errata.cavium_erratum_22375", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_22375"), user: Implementation::NONE },
/// 跨节点 `IO` 与 `collection`/`CPU` 映射可能让 `ITS` `SYNC` 挂起，不能仅按通用路由方式发同步命令。
//
// affected：
// ThunderX 多节点 ITS；IO 来源、collection/CPU 位于不同节点时。
//
// kernel：
// 按板级多节点拓扑约束 ITS/LPI 路由、collection/CPU 绑定及表分配，避免错误的跨节点 SYNC。
// 规避须在配置路由时落实，不能以无限等待或重发 SYNC 替代；可能限制中断亲和性选择。
ErratumCaviumErratum23144 => CapabilityDef { id: "errata.cavium_erratum_23144", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_23144"), user: Implementation::NONE },
/// `ICC_IAR1_EL1` 读取前后缺少所需同步；另有已去激活中断重新被呈现给 `CPU` `interface` 的问题，
/// 须同时处理确认序列和伪中断。
//
// affected：
// ThunderX #23154 与 #38545 相关的 GICv3 CPU-interface 问题。
// 参考 CPU 匹配覆盖全部修订：THUNDERX、THUNDERX_81XX、THUNDERX_83XX，
// OCTX2_98XX、OCTX2_96XX、OCTX2_95XX、OCTX2_95XXN、OCTX2_95XXMM、OCTX2_95XXO。
// 这是组合规避的型号集合，各型号对应哪个编号仍须按芯片资料分别确认。
//
//
// kernel：
// 在 ICC_IAR1_EL1 确认序列中加入要求的同步，并处理已经去激活却再次呈现的伪中断。
// 按型号核定两项规避的适用性；额外同步和过滤进入中断处理成本。
ErratumCaviumErratum23154 => CapabilityDef { id: "errata.cavium_erratum_23154", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_23154"), user: Implementation::NONE },
/// 广播 `TLBI` 可能破坏 `I`-`cache` 状态，使后续取指错误；需按规定序列维护指令缓存。
//
// affected：
// ThunderX T88 pass1.x–2.1（MIDR r0p0–r1p1）；T81 pass1.0（r0p0）。
//
// kernel：
// 在切换内存地址空间的上下文路径执行要求的 I-cache 失效及屏障，覆盖非当前 ASID 的缓存状态。
// 不能仅在普通 TLBI 调用后随意补一次维护；地址空间切换额外承担指令缓存失效与回填成本。
ErratumCaviumErratum27456 => CapabilityDef { id: "errata.cavium_erratum_27456", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_27456"), user: Implementation::NONE },
/// `TTBR` 更新与对应 `context` `synchronization` 之间，
/// `load`/`store`/`PRFM` 可能向同核心任意硬件线程递送伪 `Data` `Abort`。
//
// affected：
// ThunderX2 / Broadcom Vulcan 家族，Linux 匹配全部修订；SMT 下可能影响同核另一硬件线程。
//
// kernel：
// TTBR 写入至对应 ISB 之间禁止 load/store/PRFM，放在一个受控汇编块内。
// 覆盖全部 TTBR 切换与初始化入口，避免编译器在两个独立汇编块间插入栈访问或预取。
ErratumCaviumTx2Erratum219 => CapabilityDef { id: "errata.cavium_tx2_erratum_219", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_TX2_219"), user: Implementation::NONE },
/// `NFD0`/`NFD1` 为 1 时的特定访存翻译可能产生 `DFSC`=0`b111111` 的未定义 `Data` `Abort`，
/// 须清除相关控制位。
//
// affected：
// Fujitsu A64FX 的部分 ver1.0/1.1 实现；使用 TCR.NFD0/NFD1 的对应 TTBR 翻译时。
//
// kernel：
// 初始化与后续更新 TCR 时保持 NFD0/NFD1 清零，不继承固件遗留值。
// 其他页表与地址翻译控制位仍按各自约束配置。
ErratumFujitsuErratum010001 => CapabilityDef { id: "errata.fujitsu_erratum_010001", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_FUJITSU_010001"), user: Implementation::NONE },
/// `TLB`/`walk` `cache` 可能缓存错误 `ASID`。
/// `Linux` 在 `KPTI` `entry` `trampoline` 中清除相关 `walk`-`cache` 翻译；
/// `Moana` 必须按自己的 `TTBR`/`ASID` 布局核验触发窗口。
//
// affected：
// Falkor v1 r0p0 及 Kryo family 匹配；TTBRx_EL1 的 ASID 与 BADDR 一起变化时。
//
// kernel：
// 逐一审计 TTBR 的 ASID 与 BADDR 同时改变的路径，按 Moana 的地址空间布局排除错误 walk-cache 翻译。
// 参考 KPTI trampoline 在 TTBR 写后执行 ISB、对覆盖向量的 2 MiB 区域执行 TLBI VAE1，
// 再执行 DSB NSH。
// 该地址与范围不能直接移植；落实自身序列后测量额外 TLB 维护的切换成本。
ErratumQcomFalkorErratum1003 => CapabilityDef { id: "errata.qcom_falkor_erratum_1003", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_FALKOR_1003"), user: Implementation::NONE },
/// `TLBI` `xxIS` 后的 `DSB` 可能过早完成，必须按规避序列再次执行 `TLBI` 与完成屏障。
//
// affected：
// Falkor v1 r0p0 及 Kryo family 匹配；执行 TLBI xxIS 后接 DSB 时。
//
// kernel：
// 在受影响的失效序列中执行规定的重复 TLBI 与 DSB；将规避集中到 TLB 维护接口。
// 逐一核对本地、广播、范围失效、解除映射和权限改变的适用序列；不能只修改单个 unmap 调用。
// 重复失效及完成屏障增加页表更新和跨核 TLB 同步延迟。
ErratumQcomFalkorErratum1009 => CapabilityDef { id: "errata.qcom_falkor_erratum_1009", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_FALKOR_1009"), user: Implementation::NONE },
/// `GITS_TYPER.ITT_Entry_size` 错报 8 字节（0`x7`），实际需要 16 字节（0`xf`）；
/// 按报告值分配会使 `ITT` 布局错误。
//
// affected：
// Qualcomm QDF2400 ITS，按 SoC/ITS 身份确认。
//
// kernel：
// 将实际 ITT entry size 固定为 16 字节，所有表分配、索引和对齐据此计算。
// 不依赖原始 TYPER 的 8 字节报告；表内存预算按真实尺寸预留。
ErratumQcomQdf2400Erratum0065 => CapabilityDef { id: "errata.qcom_qdf2400_erratum_0065", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_QDF2400_0065"), user: Implementation::NONE },
/// `MMU` 关闭过渡期间可能从错误位置推测取指，必须在规定位置插入 `ISB`。
//
// affected：
// Falkor v1/v2；SCTLR_ELn.M 从 1 清为 0 的 MMU-off 过渡。
//
// kernel：
// 在 SCTLR.M 从 1 清为 0 的规定过渡序列前插入 ISB。
// 覆盖重启、低功耗和其他 MMU-off 入口；不能以写 SCTLR 之后原有的 ISB 代替。
ErratumQcomFalkorErratumE1041 => CapabilityDef { id: "errata.qcom_falkor_erratum_e1041", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_FALKOR_E1041"), user: Implementation::NONE },
/// 该实现的 `CnP` 语义与通用内核假设不兼容，即使 `ID` 宣告支持也不能启用通用 `CnP`。
//
// affected：
// NVIDIA Carmel，Linux 匹配全部修订。
//
// kernel：
// 所有 TTBR 初始化及更新路径保持 CnP=0，不因 ID 声明支持而启用通用 CnP。
// 不能继承固件设置；可能失去共享翻译结构带来的收益。
ErratumNvidiaCarmelCnpErratum => CapabilityDef { id: "errata.nvidia_carmel_cnp_erratum", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[Capability::Cnp], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_NVIDIA_CARMEL_CNP"), user: Implementation::NONE },
/// `GIC` 的 `AXI` 只能访问 32 位物理地址，放在 4 `GiB` 以上的 `ITS`/`LPI` 表不可达；
/// 不是整个 `CPU` 不能使用高内存。
//
// affected：
// Rockchip RK3566/RK3568 的 GIC600 集成；不应仅根据 Cortex CPU 型号判定。
//
// kernel：
// GIC/ITS 访问的表和数据必须分配在 4 GiB 以下，建立 32 位 DMA 地址及低地址分配约束。
// 启动时预留所需区域并检查可达性；此约束不限制 CPU 使用高地址内存。
ErratumRockchipErratum3568002 => CapabilityDef { id: "errata.rockchip_erratum_3568002", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ROCKCHIP_3568002"), user: Implementation::NONE },
/// `SoC` 没有为 `GIC` 提供 `ACE`/`ACE`-`lite`，`IP` 自身支持的 `shareability` 不能在该集成上使用；
/// 须非共享表配置及显式缓存维护。
//
// affected：
// Rockchip RK3588 的 GIC600 集成。
//
// kernel：
// 对相关 ITS/redistributor 表使用 non-shareable 属性，更新后执行设备可见所需的显式缓存维护。
// 不得把整个板级系统都视为非一致 DMA；维护成本由表更新与中断路由配置路径承担。
ErratumRockchipErratum3588001 => CapabilityDef { id: "errata.rockchip_erratum_3588001", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ROCKCHIP_3588001"), user: Implementation::NONE },
/// `CVE-2025-10263` 的跨核地址翻译勘误。
//
// affected：
// Arm 公告 112137 的受影响核心包括 Cortex-A76。即便只有一类核心受影响，
// 整个平台仍须满足规避要求。TF-A 为 RK3588 启用了 EL3 的规避。
//
// kernel：
// 核验实际启动固件及内核的规避契约。板型选择该项不表示已核验固件版本。
ErratumCve202510263 => CapabilityDef { id: "errata.cve_2025_10263", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 通用计数器可能返回错误值，破坏单调时间和 `deadline`；连续双读相等才接受结果，
/// 重试耗尽不能当作有效读数。
//
// affected：
// NXP LS2080A/LS1043A；Linux 使用 timer 节点 fsl,erratum-a008585 属性识别。
// 具体修订须由板级资料确认。
//
// kernel：
// 连续读计数器，直到相邻两次读值相等才接受；读时钟和计算 deadline 共用规避实现。
// 按板级时钟条件确定有限重试上界及耗尽处理，不能返回未经验证的值；重试增加执行时间波动。
//
//
// user：
// moana_std 等直接读 CNTVCT 的时间接口采用相同筛选和有界失败规则。
// 也可统一通过内核时间服务读取，但必须关闭未修复的直接读取路径；第三方运行库同样受约束。
ErratumFslErratumA008585 => CapabilityDef { id: "errata.fsl_erratum_a008585", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_FSL_A008585"), user: Implementation::constant("ERRATUM_FSL_A008585") },
/// 计数器可能返回异常值；连续读值之差小于 32 时才接受，内核与用户直读路径必须采用一致规则。
//
// affected：
// HiP05/06/07；Linux 按 timer 的 hisilicon,erratum-161010101 或对应 ACPI OEM 信息识别。
//
// kernel：
// 连续读取并按相邻读值的无符号差小于 32 筛选有效计数；内核计时与定时器编程共用实现。
// 重试须有经板级条件核定的上界与明确的失败处理，不能接受耗尽时仍不稳定的值。
//
//
// user：
// 直接读取 CNTVCT 的用户时间接口采用相同筛选、重试上界和失败规则。
// 使用内核时间服务时不再自行直读；不能只修复内核而保留未修复的用户快速路径。
ErratumHisiliconErratum161010101 => CapabilityDef { id: "errata.hisilicon_erratum_161010101", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISILICON_161010101"), user: Implementation::constant("ERRATUM_HISILICON_161010101") },
/// 计数器 `bit32` 翻转附近读取 `CNTVCT`/`CNTPCT` 可能得到错误组合值，使时间跳变并影响超时。
//
// affected：
// Cortex-A73，参考匹配覆盖全部修订；影响 CNTVCT/CNTPCT 在 bit32 翻转附近的读取。
//
// kernel：
// 连续读取 old、new；若 ((old ^ new) >> 32) & 1 非零则取 old，否则取 new。
// 时钟读取和 deadline 计算共用该序列，保留调用点要求的 ISB 及编译器排序；固定两次读取，无重试循环。
//
//
// user：
// moana_std 及其他直接读取 CNTVCT 的用户库使用同样的双读选择序列及排序约束。
// 通过内核时间服务时由内核完成；全局 target-feature 不会自动修复原始 MRS。
Erratum858921 => CapabilityDef { id: "errata.858921", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_858921"), user: Implementation::constant("ERRATUM_858921") },
/// 计数器 `bit10` 或更高位翻转时低位不确定，读值可能向前或向后跳变；须过滤低位异常模式并有界重读。
//
// affected：
// Allwinner A64/R18；Linux 使用 allwinner,erratum-unknown1 timer 属性；
// 不是全部 Cortex-A53 都有此问题。
//
// kernel：
// 若 ((value + 1) & 0x1ff) <= 1 则丢弃本次读值并重试；运算采用计数器宽度的回卷语义。
// 参考实现上限为 150 次，不能直接作为 Moana 默认值；须按板级计数器/CPU 频率关系证明有限重试界限。
// 耗尽时返回明确错误或进入故障处理，不把异常值用作时间或 deadline。
//
//
// user：
// 直接读计数器的用户时间库采用相同过滤及有界失败规则；也可经内核时间服务读取。
// 重试造成的最大延迟须进入时间接口预算，不能使用无限循环追求看似稳定的读数。
ErratumSun50iErratumUnknown1 => CapabilityDef { id: "errata.sun50i_erratum_unknown1", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_SUN50I_UNKNOWN1"), user: Implementation::constant("ERRATUM_SUN50I_UNKNOWN1") },
/// `next`-`page` `prefetcher` 存在多个已知缺陷；
/// 禁用每个 `context` `bank` 的 `CPRE` 后必须读回验证，不能忽略安全固件阻止寄存器修改的情况。
//
// affected：
// Arm MMU-500 的 #841119、#826419、#562869、#1047329；各编号的具体受影响版本须按器件核验。
// r2p0 起清 CPRE 前还需解除 ACR.CACHE_LOCK，并要求 Secure SACR 已解锁。
//
//
// kernel：
// SMMU reset/init 时禁用每个 context bank 的 next-page prefetch/CPRE。
// r2p0 起还须先解除 ACR.CACHE_LOCK，并确认 Secure SACR 已允许修改；写入后读回核验，
// 失败时不能继续使用该配置。
// 禁用预取可能降低设备地址翻译性能，不改变 CPU target-feature。
ErratumArmSmmuMmu500CpreErrata => CapabilityDef { id: "errata.arm_smmu_mmu_500_cpre_errata", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ARM_SMMU_MMU_500_CPRE"), user: Implementation::NONE },
/// 报告为 `Unrecoverable` 的 `SError` 实际应按 `Uncontainable` 处理，
/// 不能继续执行或把它当成普通可隔离错误。
//
// affected：
// Neoverse-N1 的 EL1 SError 路径；该项采用统一 fatal 处理，不需要单独的 MIDR 选择。
//
// kernel：
// EL1 RAS SError 处理中，对报告为 Uncorrected Unrecoverable（UEU）的此类错误进入 fatal 路径。
// 不能据该分类尝试隔离后继续执行；其他 syndrome 按各自 RAS 规则处理，
// 不能把本勘误扩展为所有错误都同类。
// 若统一错误策略已经对 UEU 与 Uncontainable 都停止执行，则直接复用，
// 不必另设勘误 cfg 或按 CPU 分派。
ErratumN11349291 => CapabilityDef { id: "errata.n1_1349291", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 依赖 `SMMU` `SEV` 完成通知可能无法可靠唤醒/观察完成，必须禁用该能力并使用有界完成协议。
//
// affected：
// Arm MMU-600，IIDR variant=0 且 revision<=2。
//
// kernel：
// 关闭对 SMMU SEV 完成通知的依赖，采用可靠的命令完成协议。
// 轮询或其他等待必须有上界和失败出口；测量额外等待成本，不以无限 WFE/轮询替代规避。
ErratumMmu6001076982 => CapabilityDef { id: "errata.mmu600_1076982", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_MMU600_1076982"), user: Implementation::NONE },
/// 广播维护和命令队列同步存在缺陷，`Linux` 禁用 `BTM` 并强制 `CMDQ` 同步；
/// 省略这些约束可能使设备继续使用过期翻译。
//
// affected：
// Arm MMU-700，参考驱动对该 product ID 不再细分修订。
//
// kernel：
// 禁用 BTM，并对需要的命令队列操作强制 CMDQ 同步，确保设备不再使用旧翻译。
// 同步等待须有上界和失败处理；显式维护及同步增加 IOMMU 映射更新延迟。
ErratumMmu7002812531 => CapabilityDef { id: "errata.mmu700_2812531", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_MMU700_2812531"), user: Implementation::NONE },
/// 跨核路由的 `SPI`/`ESPI` 按通用 `CPU`-`interface` 方式去激活可能错误，
/// 需在匹配场景使用 `distributor` `ICACTIVER` 和规定屏障。
//
// affected：
// GIC-700 variant 0/1/2，涉及跨 CPU 路由的 SPI/ESPI。
// 参考 IIDR 匹配：(IIDR & 0xff0e0fff) == 0x0400043b，或 (IIDR & 0xff0f0fff) == 0x0402043b。
// 还须根据中断有效亲和性判断是否正在非目标 CPU 上去激活，不能对所有中断套用。
//
//
// kernel：
// 对目标 CPU 不包含当前 CPU 的 SPI/ESPI，通过 distributor ICACTIVER 完成去激活。
// 结合所用 EOI 模式安排顺序；EOIR 同时去激活的路径须先等待其完成（DSB SY），再写 ICACTIVER。
// 中断类型与有效目标 CPU 仍须运行时判断；额外 MMIO/屏障进入中断完成延迟。
ErratumGic7002941627 => CapabilityDef { id: "errata.gic700_2941627", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_GIC700_2941627"), user: Implementation::NONE },
/// 读取保留 `GIC` 寄存器会产生同步 `External` `Abort`，不能把未知寄存器当作读零；
/// 应避免 `GICD_TYPER2` 读取。
//
// affected：
// ThunderX CN88xx、OcteonTX CN83xx/CN81xx、OcteonTX2 CN93xx/CN96xx/CN98xx/CNF95xx。
// 参考 GIC IIDR 匹配：(IIDR & 0xe8f00fff) == 0xa000034c。
//
//
// kernel：
// 初始化时避免读取 GICD_TYPER2，按平台已知能力约束后续流程。
// 不能先尝试读取再假定保留位返回零；探测本身就可能产生同步 External Abort。
ErratumCavium38539 => CapabilityDef { id: "errata.cavium_38539", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_38539"), user: Implementation::NONE },
/// 不同 `SMMU` 之间 `ASID`/`VMID` 不能重用同一编号，需全系统唯一分配，
/// 否则设备地址空间隔离可能被破坏。
//
// affected：
// Cavium CN88xx，多 SMMU 系统；每个 SMMU 的 context-bank 数量决定分配区间。
//
// kernel：
// 为系统内各 SMMU 固定互不重叠的 ASID/VMID 区间，依据 context-bank 数量在初始化时检查总容量。
// 所有上下文分配遵守该划分；不能只保证单个 SMMU 内唯一。
ErratumCavium27704 => CapabilityDef { id: "errata.cavium_27704", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_27704"), user: Implementation::NONE },
/// 平台可能采用共享 `IRQ` 承载多个 `SMMU` 中断来源。应按实际连接处理所有来源；
/// 不能仅凭登记编号就开启推测的实现。
//
// affected：
// ThunderX2 SMMUv3；登记表有 #74，但就近实现未可靠标明编号与共享中断 quirk 的一对一关系，
// 需厂商资料复核。
//
// kernel：
// 先用厂商资料确认 #74 的触发条件及完整规避，再定义具体 cfg。
// 已知 ThunderX2 存在共享 IRQ 的实现差异，驱动须处理所有中断来源，但尚不能把该处理等同于 #74 修复。
ErratumTx274 => CapabilityDef { id: "errata.tx2_74", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 存在第二页寄存器空间不可用的实现，须按平台约束避开 `page1`；
/// 不能把尚未证实的编号映射作为可执行配置。
//
// affected：
// ThunderX2 SMMUv3；登记表有 #126，PAGE0_REGS_ONLY 与编号的对应仍需厂商资料复核。
//
// kernel：
// 先用厂商资料确认 #126 与寄存器空间约束的对应关系，再定义具体 cfg。
// 已知 cn9900 有 PAGE0_REGS_ONLY 处理，使用 page0 偏移访问相关队列寄存器；
// 不能据此宣称 #126 已有完整规避。
ErratumTx2126 => CapabilityDef { id: "errata.tx2_126", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// 互连不支持要求的 64 位寄存器访问，必须拆分访问并使用兼容页表格式；
/// 直接通用 `readq`/`writeq` 可能不正确。
//
// affected：
// Marvell Armada-AP806 的 MMU-500 集成。
//
// kernel：
// 将相关 64 位寄存器访问拆为规定顺序的两次 32 位访问，并选用该平台兼容的页表格式。
// 统一 MMIO 封装覆盖初始化与后续维护；双次访问的顺序及中间状态必须符合硬件约定。
ErratumMmu500582743 => CapabilityDef { id: "errata.mmu500_582743", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_MMU500_582743"), user: Implementation::NONE },
/// 部分 `distributor` 访问需要按中断所属芯片路由到 `GICD` `alias`，使用统一 `base` 会访问错误实例。
//
// affected：
// NVIDIA T241 多芯片平台；参考识别同时要求 GIC IIDR=0x0402043b 与 SMCCC SoC ID=0x036b0241。
//
// kernel：
// 按 SPI/ESPI 所属芯片计算 GICD alias，集中处理受影响的 distributor 寄存器访问。
// 别名布局由板级拓扑固定并在初始化时核验；不能把全部中断路由到同一个 GICD base。
ErratumT241Fabric4 => CapabilityDef { id: "errata.t241_fabric_4", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_T241_FABRIC_4"), user: Implementation::NONE },
/// `SMMU` 配置预取命令有缺陷，应跳过预取而保留实际配置、失效与完成同步；预取不能作为正确性前提。
//
// affected：
// HiP06/07 SMMUv3；Linux 用 hisilicon,broken-prefetch-cmd 或平台模型选择。
//
// kernel：
// 跳过有问题的 CMD_PREFETCH_CONFIG 预取，保留真正的配置、翻译失效与完成同步。
// 可能失去预取的性能收益，但不能用缺陷预取命令代替必要的同步。
ErratumHisi161010701 => CapabilityDef { id: "errata.hisi_161010701", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_161010701"), user: Implementation::NONE },
/// `GICD_TYPER` 错报 `ESPI`/相邻保留位，驱动可能尝试管理不存在的中断，需修正能力解码。
//
// affected：
// HiP06/07 GIC；Linux 分别匹配 IIDR 0x0204043b 和 0x00000000。
//
// kernel：
// 修正 GICD_TYPER 的 ESPI 与相邻 RES0 字段解码，不为不存在的中断建立资源或访问寄存器。
// 修正规则仅用于匹配设备，不改变其他 GIC 的能力解析。
ErratumHisi161010803 => CapabilityDef { id: "errata.hisi_161010803", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_161010803"), user: Implementation::NONE },
/// 事件计数器写入不可靠，不能用写初值方案统计；需只读差值/回卷处理，并配合 `HARDEN_DISABLE`。
//
// affected：
// HiP08 SMMU PMCG；Linux 由平台/ACPI IORT 模型选择。
//
// kernel：
// 不写入计数器初值，通过只读采样的差值及回卷计算事件数量。
// 采样周期须防止无法辨认的多次回卷；停用时还须采用 hisi_162001900 的完整规避。
ErratumHisi162001800 => CapabilityDef { id: "errata.hisi_162001800", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::ErratumHisi162001900], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_162001800"), user: Implementation::NONE },
/// `PMU` `disable` 有时不能真正停止计数器，导致错误统计或残留中断；需强制禁用计数器的完整序列。
//
// affected：
// HiP08/09/09A/10/10C/11 PMCG；具体模型由平台数据/固件确认。
//
// kernel：
// 采用 HARDEN_DISABLE 对应的完整停用顺序与寄存器编程，确保计数器实际停止。
// 重新启用时恢复所需设置；不能只写通用 PMU disable 后假定统计和中断来源均已停止。
ErratumHisi162001900 => CapabilityDef { id: "errata.hisi_162001900", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_162001900"), user: Implementation::NONE },
/// `GIC` 使用的 `affinity` 层级编码与通用 `MPIDR` 映射不同，
/// 直接通用编码可能把 `SGI`/`SPI` 发往错误 `CPU`。
//
// affected：
// ASR8601 GICv3 集成；Linux compatible 为 asr,asr8601-gic-v3。
//
// kernel：
// 按 ASR8601 集成要求下移 MPIDR affinity 层级，再编码 GIC SGI/SPI 路由。
// 统一路由转换接口，在初始化时核验 CPU 到 GIC affinity 的映射，避免中断发给错误 CPU。
ErratumAsr8601001 => CapabilityDef { id: "errata.asr_8601001", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ASR_8601001"), user: Implementation::NONE },
/// `GIC` 安全状态集成不符合通用安全性假设，`Group0`/优先级屏蔽不能照常处理；
/// 需结合实际固件权限选择正确路径。
//
// affected：
// Rockchip RK3399；Linux 同时检查对应 GIC IIDR/mask 和 rockchip,rk3399 compatible。
//
// kernel：
// 核验固件暴露的 Group0/安全状态和写权限，再选择允许的 DS 配置与中断处理路径。
// 不能可靠提供优先级屏蔽时禁用相应策略，不对外承诺该路径的 NMI 能力；不得盲写安全寄存器。
ErratumRk3399Gic => CapabilityDef { id: "errata.rk3399_gic", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_RK3399_GIC"), user: Implementation::NONE },
/// 特定访存与 64 位整数 `multiply`-`accumulate` 序列可能产生错误结果，
/// `LLVM` 通过调整机器指令序列规避。
//
// affected：
// Cortex-A53；精确受影响修订仍需厂商勘误文档确认。
//
// compiler：
// LLVM 列出 fix-cortex-a53-835769 候选后端开关，但尚未确认本项目 rustc 的可用、无诊断传参方式。
// 也须确认所选 target-cpu 是否默认启用修复，不能推断名称相近就已生效；目前不提供可执行参数。
//
//
// kernel：
// 内核代码及所有目标依赖须采用经验证的编译器规避，启动与内联汇编单独审计。
// 确认工具链入口、受影响序列及反汇编结果前，不输出未经验证的 target-feature，
// 也不设无实现用途的 cfg。
//
//
// user：
// 用户程序、运行库和预编译输入均须满足同一指令序列约束；仅修复内核无效。
// 编译器规避不自动修复手写汇编；重排或插入指令可能增加代码体积与执行成本。
ErratumA53835769 => CapabilityDef { id: "errata.a53_835769", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// `Spectre`-`v1`：攻击者利用错误的条件分支预测绕过边界检查，通过推测访问及缓存等侧信道泄漏数据。
//
// affected：
// 具有相关推测执行行为的 CPU，以及使用不可信索引、长度或指针访问敏感数据的代码。
// 适用性同时取决于硬件和具体访问路径；CSV2、SSBS 或普通边界检查不能证明本项已被缓解。
//
//
// compiler：
// 没有一个全局 target-feature 能完成 Spectre-v1 防护；受控汇编须表达正确的操作数、
// 依赖与编译器约束。
// 如采用 SB 指令，须另行核验其硬件支持；支持某条屏障指令不表示全部敏感路径已获保护。
//
//
// kernel：
// 审计系统调用参数、uaccess 和攻击者可控索引等路径，
// 使用保留数据依赖的索引/指针约束与所需 CSDB 等序列。
// 逐一检查最终指令，避免编译器优化破坏约束；普通 Rust 越界检查、
// volatile 或内存排序屏障不等同于推测访问防护。
// 代价主要落在敏感访问路径；避免无差别地给所有内存访问添加屏障。
//
//
// user：
// 用户运行库及应用自身处理不可信输入、解释执行或进程内隔离时，也须保护相应的敏感访问路径。
// 内核防护不能自动保护用户地址空间内的秘密；cfg 仅选择已编写的防护实现，
// 不会自动审计或改写第三方代码。
MitigationV1 => CapabilityDef { id: "mitigations.v1", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MITIGATION_V1"), user: Implementation::constant("MITIGATION_V1") },
/// `Spectre`-`v2`：攻击者训练间接分支预测，使受害者推测跳转到泄漏数据的指令序列。
//
// affected：
// 逐核结合型号/修订、ID_AA64PFR0_EL1.CSV2 的定义及固件信息判断；
// CSV2 的硬件保证与 BHB 风险须分别核验。
// 未确认硬件不受影响时，
// 核验 SMCCC ARCH_FEATURES 对 ARCH_WORKAROUND_1 的返回值及实际 SMC/HVC 调用通道。
// 固件未提供接口不等于 CPU 不受影响；异构系统须覆盖每类 CPU。
//
//
// compiler：
// BTI、PAC、SLS 硬化或设置 target-cpu 都不等同于完成 Spectre-v2 缓解。
// 异常入口及跳板若参与规避，须核验最终向量布局、指令顺序与屏障位置。
//
//
// kernel：
// 按板级 CPU/固件约定落实预测器缓解，在用户进入内核、地址空间切换等所需信任边界执行。
// 具体使用 ARCH_WORKAROUND_1 或已核实的 CPU 专用序列；
// 专用序列不能自动替代更高异常级别所需的固件修复。
// 硬件已保证不受影响的 CPU 只需完成核验；其他 CPU 的清理或固件调用会增加入口和切换延迟。
// 与 BHB 缓解联合审核，确认可以替代后合并重复调用，不能仅因接口名称类似而省略。
//
//
// user：
// 进程之间及用户/内核之间的相应边界由内核落实；普通用户程序无需输出额外 target-feature。
// 同一进程内执行不可信代码时仍须独立设计预测器隔离，不能把内核边界防护视为进程内沙箱保证。
MitigationV2 => CapabilityDef { id: "mitigations.v2", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MITIGATION_V2"), user: Implementation::NONE },
/// `Spectre`-`v3a`：推测读取本无权访问的系统寄存器，通过侧信道泄漏其中的信息，例如特权向量地址。
//
// affected：
// 参考 CPU 匹配包括 Cortex-A57、Cortex-A72 的全部修订。
// Linux 对应处理通过 EL2 间接向量跳板，避免 guest 利用 VBAR_EL2 泄漏 hypervisor 地址布局。
// 该处理不能直接作为 Moana 纯 EL1 的规避；EL0 对 EL1 的具体寄存器风险及可用方案仍须核验。
//
//
// kernel：
// 先确认板级 CPU、运行异常级别及需保护的系统寄存器，再确定 EL1 所需的软件与固件职责。
// 目前没有已确认的 Moana EL1 完整方案，因此不分配规避 cfg，也不把 Linux 的 EL2 跳板当作现成实现。
// 固件或更高异常级别的保护须由其自身落实；本条保持未实现，不能用选择开关宣称已缓解。
MitigationV3a => CapabilityDef { id: "mitigations.v3a", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
/// `Spectre`-`v4`：加载在较早存储的地址尚未解析时推测越过该存储，使用旧值并可能泄漏敏感数据。
//
// affected：
// 逐核核验型号/修订和 ID_AA64PFR1_EL1.SSBS；支持 SSBS 说明存在控制机制，不表示已经启用缓解。
// 不支持硬件控制时，核验 SMCCC ARCH_FEATURES 对 ARCH_WORKAROUND_2 的返回值及固件实际行为。
// 硬件 PSTATE 控制与用户直接读写 SSBS 的能力等级不同，
// 本项不强制依赖提供 HWCAP_SSBS 的 features.ssbs。
// 使用 SSBS 时还须核对 errata.3194386 的适用性；受影响的 board 必须同时选择并落实该勘误。
//
//
// compiler：
// 本项不自动输出 +ssbs：该参数只允许相应指令编码，既不会设置 PSTATE，也不能替代固件方案。
// 硬件控制由经核验的专用寄存器操作/汇编实现；如另选 codegen.ssbs，仍须满足该策略的能力前提。
//
//
// kernel：
// 选中本项后按板级约定落实固定的 SSB 限制策略，不引入 Linux 式按任务选择启停的控制接口。
// 硬件路径核验 SSBS 后设置 PSTATE.SSBS=0，并配置异常入口的 SCTLR_EL1.DSSBS=0；
// 正确维护任务保存状态和返回状态。
// 不能依赖用户遗留的 SSBS 值保护内核；受同步勘误影响的写入必须执行相应屏障。
// 固件路径使用 ARCH_WORKAROUND_2 启用限制，按接口保证核对其跨入口、切换及恢复后的有效范围。
// 启用限制可能降低推测访存性能；固件调用与屏障的频次和延迟须按实际路径评估。
//
//
// user：
// 普通用户程序通过内核配置获得相应运行状态，无需为本项设置 +ssbs。
// 若硬件允许 EL0 直接修改 SSBS，用户仍能改变自身状态；固定内核策略不等于硬件禁止用户自行关闭。
// 需进程内隔离的运行时须维持自己的限制状态，
// 不能依赖 HWCAP_SSBS 的存在或内核恢复状态来覆盖整个用户执行过程。
MitigationV4 => CapabilityDef { id: "mitigations.v4", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MITIGATION_V4"), user: Implementation::NONE },
/// `Spectre`-`BHB`：攻击者操纵分支历史，使受害者在跨信任边界后发生可用于泄漏数据的错误分支预测。
//
// affected：
// 逐核检查型号/修订、CSV2.3 的硬件保证、ID_AA64MMFR1_EL1.ECBHB 及 CLRBHB 指令能力。
// 较早的 CSV2 保证不能单独排除 BHB；支持 ECBHB 表示异常进入时有硬件清理，也须核对实际受保护边界。
// 软件循环及迭代次数取决于 CPU；不能把一个型号的序列当成全部 AArch64 的通用清理。
// 固件路径须核验 ARCH_WORKAROUND_3 的可用性和实际 SMC/HVC 调用通道。
//
//
// compiler：
// 不输出 LLVM 候选 +clrbhb；允许编译器识别该指令不会自动在异常向量中插入正确的清理序列。
// 专用汇编须核验指令编码、CPU 支持、同步要求及向量布局；
// HINT 编码在旧 CPU 上不报错也不能证明清理有效。
//
//
// kernel：
// 在相应异常入口尽早落实历史清理，避免在清理前执行受污染历史影响的敏感间接分支。
// 按硬件保证采用无需软件清理的路径，或使用已核实的 CLRBHB 序列、CPU 专用固定次数循环、
// ARCH_WORKAROUND_3。
// 循环次数与具体指令序列作为该 CPU 实现的固定常量；CPU 对应关系及实现未确认前不能开放该路径。
// 本项要求 v2 策略同时完成硬件核验或软件缓解；只清理 BHB 不能覆盖仍存在的普通 v2 风险。
// ARCH_WORKAROUND_3 可按接口保证替代相应 ARCH_WORKAROUND_1 调用，避免重复开销；
// 不能一并删除其他必要的 CPU 专用操作。
// 清理循环、指令及固件调用的成本进入系统调用和异常入口预算；用户进程间所需边界也须逐一核对。
//
//
// user：
// 普通用户程序依赖内核落实相应边界，无需全局开启 clrbhb 编译参数。
// 进程内沙箱的信任切换仍需独立方案；不能认为发生过一次系统调用便使后续所有分支历史都可信。
MitigationBhb => CapabilityDef { id: "mitigations.bhb", status: Status::Unimplemented,
 hwcap: None, requires: &[Capability::MitigationV2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MITIGATION_BHB"), user: Implementation::NONE },
/// `SLS`（`Straight`-`line` `speculation`）：`CPU` 在部分无条件控制转移后，
/// 沿其后的顺序地址推测执行本不应执行的指令。
//
// affected：
// 按芯片资料判断相关返回及间接分支的推测行为；需要覆盖内核和用户代码，不能仅凭 CSV2、
// SSBS 或 BTI 判定已缓解。
// LLVM 的 harden-sls-retbr 针对 RET/BR，harden-sls-blr 针对 BLR；它们不是所有控制转移的通用修复。
// 手写 ERET 等异常入口/返回序列不会因普通函数的代码生成开关自动修复，须按硬件要求单独审查。
//
//
// compiler：
// 对于 -Ctarget-feature=+harden-sls-retbr,+harden-sls-blr，
// 当前工具链报 unknown and unstable feature 警告。
// 两种目标的探针均可生成 RET 后的 DSB SY/ISB 及 BLR 替代跳板，
// 但这不能作为可无警告接入构建的参数承诺。
// 不压制警告，也不把候选开关放入可输出字段；待确认受支持的入口及最终链接结果后再定义强制编译参数。
//
//
// kernel：
// 经核验的工具链对内核及其目标依赖统一执行 SLS 硬化；启动汇编、异常返回和内联汇编分别补齐所需序列。
// 检查最终 ELF 的屏障与间接调用跳板，不能只检查普通 Rust 函数或 cfg 是否存在。
// 硬化会增加代码体积、指令缓存压力及部分调用开销；尚未确认可用的构建入口，
// 因此暂不输出参数或分配替代它的 cfg。
//
//
// user：
// 所有用户程序及其依赖执行相同的编译器硬化，手写汇编和预编译输入另行核验；
// 只处理内核不能修复用户代码。
// 最终链接须正确保留和解析编译器生成的跳板，静态库及 LTO 产物也须检查最终机器码。
MitigationSls => CapabilityDef { id: "mitigations.sls", status: Status::Unimplemented,
 hwcap: None, requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },
}
