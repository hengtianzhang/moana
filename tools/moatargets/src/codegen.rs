//! 编译器指令扩展策略；与硬件能力及配置常量分开。

use crate::catalog::catalog;
use crate::{Capability, ConfigError, Scope};

/// `LLVM` 有效指令集引出的附加能力约束。
#[derive(Clone, Copy, Debug)]
pub struct ConditionalRequirement {
    /// 生效条件，不带正负号。
    pub target_feature: &'static str,
    /// 条件满足时必须已选的能力。
    pub requires: &'static [Capability],
}

/// 一个编译策略的实际参数和前提。
#[derive(Clone, Copy, Debug)]
pub struct CodegenDef {
    /// 目录标识。
    pub id: &'static str,
    /// 可用作用侧。
    pub scopes: &'static [Scope],
    /// `rustc` 的 `target`-`feature` 参数。
    pub target_features: &'static [&'static str],
    /// 硬件及实现前提。
    pub requires: &'static [Capability],
    /// 与其他指令集组合后的附加前提。
    pub requires_if: &'static [ConditionalRequirement],
}

impl CodegenDef {
    pub(crate) fn requirements(self, choices: &[Codegen]) -> impl Iterator<Item = Capability> {
        self.requires.iter().copied().chain(
            self.requires_if
                .iter()
                .filter(move |condition| {
                    choices.iter().any(|strategy| {
                        strategy
                            .definition()
                            .target_features
                            .iter()
                            .any(|flag| flag.strip_prefix('+') == Some(condition.target_feature))
                    })
                })
                .flat_map(|condition| condition.requires.iter().copied()),
        )
    }
}

catalog! {
    /// 编译器指令扩展策略目录。
    pub enum Codegen;

    /// 条目的完整约束。
    fn definition -> CodegenDef;

    /// 用户目标的基础指令集。全局构建使用用户 ABI 默认的 `NEON`。
Neon => CodegenDef {
                id: "codegen.neon",
                scopes: &[Scope::User],
                target_features: &["+neon"],
                requires: &[Capability::Asimd],
                requires_if: &[],
            },
    /// 全局允许 `AES` 与 `PMULL`，两项能力均须具备。
Aes => CodegenDef {
                id: "codegen.aes",
                scopes: &[Scope::User],
                target_features: &["+aes"],
                requires: &[Capability::Aes, Capability::Pmull],
                requires_if: &[],
            },
    /// 共用开关同时允许 `SHA`-1 与 `SHA`-256；单项能力可通过受控实现使用。
Sha2 => CodegenDef {
                id: "codegen.sha2",
                scopes: &[Scope::User],
                target_features: &["+sha2"],
                requires: &[Capability::Sha1, Capability::Sha2],
                requires_if: &[],
            },
    /// 允许通用寄存器 `CRC32`/`CRC32C` 指令，与内核 `softfloat` 不冲突，无新增任务状态。
Crc => CodegenDef {
                id: "codegen.crc",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+crc"],
                requires: &[Capability::Crc32],
                requires_if: &[],
            },
    /// 允许使用通用寄存器执行 `LSE` 原子指令。
Lse => CodegenDef {
                id: "codegen.lse",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+lse"],
                requires: &[Capability::Atomics],
                requires_if: &[],
            },
    /// 全局允许标量及 `SIMD` `FP16`，两类能力均须具备；仅保存 `FPSIMD` 状态不足以放行。
Fp16 => CodegenDef {
                id: "codegen.fp16",
                scopes: &[Scope::User],
                target_features: &["+fp16"],
                requires: &[Capability::Fphp, Capability::Asimdhp],
                requires_if: &[],
            },
    /// 允许使用 `SIMD` 舍入倍增乘加与乘减指令。
Rdm => CodegenDef {
                id: "codegen.rdm",
                scopes: &[Scope::User],
                target_features: &["+rdm"],
                requires: &[Capability::Asimdrdm],
                requires_if: &[],
            },
    /// 允许使用 JavaScript 数值转换指令。
Jsconv => CodegenDef {
                id: "codegen.jsconv",
                scopes: &[Scope::User],
                target_features: &["+jsconv"],
                requires: &[Capability::Jscvt],
                requires_if: &[],
            },
    /// 允许使用复数乘加及加法指令。
Fcma => CodegenDef {
                id: "codegen.fcma",
                scopes: &[Scope::User],
                target_features: &["+fcma"],
                requires: &[Capability::Fcma],
                requires_if: &[],
            },
    /// 允许使用 `RCpc` 获取语义的加载指令。
Rcpc => CodegenDef {
                id: "codegen.rcpc",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+rcpc"],
                requires: &[Capability::Lrcpc],
                requires_if: &[],
            },
    /// 允许使用 `DC CVAP` 清理缓存到持久化点。
Dpb => CodegenDef {
                id: "codegen.dpb",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+dpb"],
                requires: &[Capability::Dcpop],
                requires_if: &[],
            },
    /// 允许普通 `SHA`-3 辅助操作与 `SHA`-512，且隐含 `SHA`-1/`SHA`-256；
    /// 不改变各 `HWCAP` 的独立含义。
Sha3 => CodegenDef {
                id: "codegen.sha3",
                scopes: &[Scope::User],
                target_features: &["+sha3"],
                requires: &[
                    Capability::Sha3,
                    Capability::Sha512,
                    Capability::Sha1,
                    Capability::Sha2,
                ],
                requires_if: &[],
            },
    /// 共用开关覆盖 `SM3` 与 `SM4`；两项能力均须具备。
Sm4 => CodegenDef {
                id: "codegen.sm4",
                scopes: &[Scope::User],
                target_features: &["+sm4"],
                requires: &[Capability::Sm3, Capability::Sm4],
                requires_if: &[],
            },
    /// 允许使用整数向量点积指令。
Dotprod => CodegenDef {
                id: "codegen.dotprod",
                scopes: &[Scope::User],
                target_features: &["+dotprod"],
                requires: &[Capability::Asimddp],
                requires_if: &[],
            },
    /// `LLVM` 隐含完整 `FP16`；显式输出 +`fp16` 并要求两类 `FP16` 能力。
Sve => CodegenDef {
                id: "codegen.sve",
                scopes: &[Scope::User],
                target_features: &["+sve", "+fp16"],
                requires: &[Capability::Sve, Capability::Fphp, Capability::Asimdhp],
                requires_if: &[],
            },
    /// `FHM` 编译开关还允许完整 `FP16`，故显式声明 +`fp16` 与相应能力。
Fhm => CodegenDef {
                id: "codegen.fhm",
                scopes: &[Scope::User],
                target_features: &["+fhm", "+fp16"],
                requires: &[Capability::Asimdfhm, Capability::Fphp, Capability::Asimdhp],
                requires_if: &[],
            },
    /// 允许使用数据无关时序控制指令。
Dit => CodegenDef {
                id: "codegen.dit",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+dit"],
                requires: &[Capability::Dit],
                requires_if: &[],
            },
    /// 允许使用带立即数偏移的 `RCpc` 加载和存储指令。
Rcpc2 => CodegenDef {
                id: "codegen.rcpc2",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+rcpc2"],
                requires: &[Capability::Ilrcpc],
                requires_if: &[],
            },
    /// 允许使用条件标志操作指令。
Flagm => CodegenDef {
                id: "codegen.flagm",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+flagm"],
                requires: &[Capability::Flagm],
                requires_if: &[],
            },
    /// 允许使用推测存储旁路控制指令。
Ssbs => CodegenDef {
                id: "codegen.ssbs",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+ssbs"],
                requires: &[Capability::Ssbs],
                requires_if: &[],
            },
    /// 允许使用推测屏障指令。
Sb => CodegenDef {
                id: "codegen.sb",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+sb"],
                requires: &[Capability::Sb],
                requires_if: &[],
            },
    /// 全局允许地址和通用指针认证指令，两类密钥支持均须落实；本策略不自动启用返回地址插桩。
Pauth => CodegenDef {
                id: "codegen.pauth",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+paca", "+pacg"],
                requires: &[Capability::Paca, Capability::Pacg],
                requires_if: &[],
            },
    /// 允许使用 `DC CVADP` 清理缓存到更深持久化点。
Dpb2 => CodegenDef {
                id: "codegen.dpb2",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+dpb2"],
                requires: &[Capability::Dcpodp],
                requires_if: &[],
            },
    /// `SVE2` 隐含 `SVE` 与完整 `FP16`，显式列出以便合并策略和验证；各可选 `SVE` 子扩展仍独立核验。
Sve2 => CodegenDef {
                id: "codegen.sve2",
                scopes: &[Scope::User],
                target_features: &["+sve2", "+sve", "+fp16"],
                requires: &[
                    Capability::Sve2,
                    Capability::Sve,
                    Capability::Fphp,
                    Capability::Asimdhp,
                ],
                requires_if: &[],
            },
    /// 允许使用向指定整数宽度舍入的浮点指令。
Frintts => CodegenDef {
                id: "codegen.frintts",
                scopes: &[Scope::User],
                target_features: &["+frintts"],
                requires: &[Capability::Frint],
                requires_if: &[],
            },
    /// 普通 `SIMD` `I8MM`；若同侧有效 `ISA` 含 `SVE`，还会允许 `SVE` `I8MM`，须额外核验相应子能力。
I8mm => CodegenDef {
                id: "codegen.i8mm",
                scopes: &[Scope::User],
                target_features: &["+i8mm"],
                requires: &[Capability::I8mm],
                requires_if: &[ConditionalRequirement {
                    target_feature: "sve",
                    requires: &[Capability::Svei8mm],
                }],
            },
    /// `SVE` `FP32` 矩阵运算，并包含 `SVE`/完整 `FP16` 的代码生成前提。
F32mm => CodegenDef {
                id: "codegen.f32mm",
                scopes: &[Scope::User],
                target_features: &["+sve", "+fp16", "+f32mm"],
                requires: &[
                    Capability::Svef32mm,
                    Capability::Sve,
                    Capability::Fphp,
                    Capability::Asimdhp,
                ],
                requires_if: &[],
            },
    /// `SVE` `FP64` 矩阵运算，并包含 `SVE`/完整 `FP16` 的代码生成前提。
F64mm => CodegenDef {
                id: "codegen.f64mm",
                scopes: &[Scope::User],
                target_features: &["+sve", "+fp16", "+f64mm"],
                requires: &[
                    Capability::Svef64mm,
                    Capability::Sve,
                    Capability::Fphp,
                    Capability::Asimdhp,
                ],
                requires_if: &[],
            },
    /// 普通 `BF16`；若同侧有效 `ISA` 含 `SVE`，还会允许 `SVE` `BF16`，须额外核验相应子能力。
Bf16 => CodegenDef {
                id: "codegen.bf16",
                scopes: &[Scope::User],
                target_features: &["+bf16"],
                requires: &[Capability::Bf16],
                requires_if: &[ConditionalRequirement {
                    target_feature: "sve",
                    requires: &[Capability::Svebf16],
                }],
            },
    /// 允许访问架构随机数寄存器。
Rand => CodegenDef {
                id: "codegen.rand",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+rand"],
                requires: &[Capability::Rng],
                requires_if: &[],
            },
    /// 允许 `BTI` 指令；`landing` `pad` 插桩、`ELF` 属性及 `guarded` 页映射另行配套。
Bti => CodegenDef {
                id: "codegen.bti",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+bti"],
                requires: &[Capability::Bti],
                requires_if: &[],
            },
    /// 允许 `MTE` 指令，不选择 `tag` 分配策略或 `MTE3`/仅写检查等子模式。
Mte => CodegenDef {
                id: "codegen.mte",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+mte"],
                requires: &[Capability::Mte],
                requires_if: &[],
            },
    /// 允许使用特权访问禁止指令。
Pan => CodegenDef {
                id: "codegen.pan",
                scopes: &[Scope::Kernel],
                target_features: &["+pan"],
                requires: &[Capability::Pan],
                requires_if: &[],
            },
    /// 允许访问 `PMUv3` 性能监控寄存器。
Pmuv3 => CodegenDef {
                id: "codegen.pmuv3",
                scopes: &[Scope::Kernel],
                target_features: &["+pmuv3"],
                requires: &[Capability::Pmuv3],
                requires_if: &[],
            },
    /// 允许访问 `RAS` 错误记录寄存器。
Ras => CodegenDef {
                id: "codegen.ras",
                scopes: &[Scope::Kernel],
                target_features: &["+ras"],
                requires: &[Capability::Ras],
                requires_if: &[],
            },
}

impl Codegen {
    pub(crate) fn infer(
        scope: Scope,
        has: impl Fn(Capability) -> bool,
    ) -> Result<Vec<Self>, ConfigError> {
        let choices: Vec<_> = Self::ALL
            .iter()
            .copied()
            .filter(|&choice| {
                let definition = choice.definition();
                // 用户 ABI 已启用 NEON。
                choice != Self::Neon
                    && definition.scopes.contains(&scope)
                    && definition.requires.iter().copied().all(&has)
            })
            .collect();
        if let Some(missing) = choices
            .iter()
            .flat_map(|choice| choice.definition().requirements(&choices))
            .find(|&capability| !has(capability))
        {
            return Err(ConfigError::MissingCapability(missing));
        }
        Ok(choices)
    }
}
