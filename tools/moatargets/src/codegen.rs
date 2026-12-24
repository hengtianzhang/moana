//! Compiler policy for instruction set extensions, separate from hardware capabilities and
//! configuration constants.

use crate::catalog::catalog;
use crate::{Capability, ConfigError, Scope};

/// Additional capabilities required by the effective `LLVM` instruction set.
#[derive(Clone, Copy, Debug)]
pub struct ConditionalRequirement {
    /// Triggering condition without the leading plus or minus sign.
    pub target_feature: &'static str,
    /// Capability that must already be selected when the condition holds.
    pub requires: &'static [Capability],
}

/// Compiler arguments and prerequisites for a policy.
#[derive(Clone, Copy, Debug)]
pub struct CodegenDef {
    /// Catalog identifier.
    pub id: &'static str,
    /// Build components to which this policy applies.
    pub scopes: &'static [Scope],
    /// The `rustc` `target-feature` argument.
    pub target_features: &'static [&'static str],
    /// Hardware and implementation prerequisites.
    pub requires: &'static [Capability],
    /// Additional prerequisites when combined with other instruction sets.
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
    /// Catalog of compiler policies for instruction set extensions.
    pub enum Codegen;

    /// All constraints for this entry.
    fn definition -> CodegenDef;

    /// Baseline instruction set for user programs. The build uses NEON by default as
    /// required by the user ABI.
Neon => CodegenDef {
                id: "codegen.neon",
                scopes: &[Scope::User],
                target_features: &["+neon"],
                requires: &[Capability::Asimd],
                requires_if: &[],
            },
    /// Enable `AES` and `PMULL` globally. Both capabilities are required.
Aes => CodegenDef {
                id: "codegen.aes",
                scopes: &[Scope::User],
                target_features: &["+aes"],
                requires: &[Capability::Aes, Capability::Pmull],
                requires_if: &[],
            },
    /// Shared switch enables both `SHA`-1 and `SHA`-256. Individual capability can be used under
    /// controlled access.
Sha2 => CodegenDef {
                id: "codegen.sha2",
                scopes: &[Scope::User],
                target_features: &["+sha2"],
                requires: &[Capability::Sha1, Capability::Sha2],
                requires_if: &[],
            },
    /// Allow generic register `CRC32`/`CRC32C` instructions, compatible with kernel `softfloat`, no
    /// additional task state.
Crc => CodegenDef {
                id: "codegen.crc",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+crc"],
                requires: &[Capability::Crc32],
                requires_if: &[],
            },
    /// Allow execution of `LSE` atomic instructions using general-purpose registers.
Lse => CodegenDef {
                id: "codegen.lse",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+lse"],
                requires: &[Capability::Atomics],
                requires_if: &[],
            },
    /// Global allow scalar and SIMD `FP16`. Both capability types must be present. Mere
    /// preservation of `FPSIMD` state is insufficient.
Fp16 => CodegenDef {
                id: "codegen.fp16",
                scopes: &[Scope::User],
                target_features: &["+fp16"],
                requires: &[Capability::Fphp, Capability::Asimdhp],
                requires_if: &[],
            },
    /// Allow usage of SIMD rounding, scale, multiply-accumulate and multiply-subtract instructions.
Rdm => CodegenDef {
                id: "codegen.rdm",
                scopes: &[Scope::User],
                target_features: &["+rdm"],
                requires: &[Capability::Asimdrdm],
                requires_if: &[],
            },
    /// Allow usage of JavaScript numeric conversion instructions.
Jsconv => CodegenDef {
                id: "codegen.jsconv",
                scopes: &[Scope::User],
                target_features: &["+jsconv"],
                requires: &[Capability::Jscvt],
                requires_if: &[],
            },
    /// Supports complex multiply-accumulate and add instructions.
Fcma => CodegenDef {
                id: "codegen.fcma",
                scopes: &[Scope::User],
                target_features: &["+fcma"],
                requires: &[Capability::Fcma],
                requires_if: &[],
            },
    /// Allow use of `RCpc` for semantic load instructions.
Rcpc => CodegenDef {
                id: "codegen.rcpc",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+rcpc"],
                requires: &[Capability::Lrcpc],
                requires_if: &[],
            },
    /// Allows using `DC CVAP` to clean the cache to a persistence point.
Dpb => CodegenDef {
                id: "codegen.dpb",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+dpb"],
                requires: &[Capability::Dcpop],
                requires_if: &[],
            },
    /// Allows regular `SHA`-3 auxiliary operations alongside `SHA`-512, and implicitly includes
    /// `SHA`-1/`SHA`-256. Does not alter the individual meanings of any `HWCAP`.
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
    /// Shared switch covers `SM3` and `SM4`. Both capabilities must be present.
Sm4 => CodegenDef {
                id: "codegen.sm4",
                scopes: &[Scope::User],
                target_features: &["+sm4"],
                requires: &[Capability::Sm3, Capability::Sm4],
                requires_if: &[],
            },
    /// Enable usage of integer vector dot product instructions.
Dotprod => CodegenDef {
                id: "codegen.dotprod",
                scopes: &[Scope::User],
                target_features: &["+dotprod"],
                requires: &[Capability::Asimddp],
                requires_if: &[],
            },
    /// `LLVM` implicitly includes full `FP16`. Explicit output with +`fp16` requires both types of
    /// `FP16` capability.
Sve => CodegenDef {
                id: "codegen.sve",
                scopes: &[Scope::User],
                target_features: &["+sve", "+fp16"],
                requires: &[Capability::Sve, Capability::Fphp, Capability::Asimdhp],
                requires_if: &[],
            },
    /// The `FHM` build switch also enables full `FP16`, so explicit declaration of +`fp16` along
    /// with the corresponding capability is required.
Fhm => CodegenDef {
                id: "codegen.fhm",
                scopes: &[Scope::User],
                target_features: &["+fhm", "+fp16"],
                requires: &[Capability::Asimdfhm, Capability::Fphp, Capability::Asimdhp],
                requires_if: &[],
            },
    /// Allow usage of data-independent timing control instructions.
Dit => CodegenDef {
                id: "codegen.dit",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+dit"],
                requires: &[Capability::Dit],
                requires_if: &[],
            },
    /// Allow use of `RCpc` load and store instructions with immediate offset.
Rcpc2 => CodegenDef {
                id: "codegen.rcpc2",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+rcpc2"],
                requires: &[Capability::Ilrcpc],
                requires_if: &[],
            },
    /// Conditional flag operation instructions are allowed.
Flagm => CodegenDef {
                id: "codegen.flagm",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+flagm"],
                requires: &[Capability::Flagm],
                requires_if: &[],
            },
    /// Allow use of speculative store bypass control instructions.
Ssbs => CodegenDef {
                id: "codegen.ssbs",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+ssbs"],
                requires: &[Capability::Ssbs],
                requires_if: &[],
            },
    /// Allow the use of speculative barrier instructions.
Sb => CodegenDef {
                id: "codegen.sb",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+sb"],
                requires: &[Capability::Sb],
                requires_if: &[],
            },
    /// Allow address and generic pointer authentication instructions globally. Both key types
    /// require support. This policy does not automatically enable return address instrumentation.
Pauth => CodegenDef {
                id: "codegen.pauth",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+paca", "+pacg"],
                requires: &[Capability::Paca, Capability::Pacg],
                requires_if: &[],
            },
    /// Allow `DC CVADP` to clean caches to the point of deep persistence.
Dpb2 => CodegenDef {
                id: "codegen.dpb2",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+dpb2"],
                requires: &[Capability::Dcpodp],
                requires_if: &[],
            },
    /// `SVE2` implies `SVE` and full `FP16`. Explicitly listed for merge policy and validation.
    /// Individual optional `SVE` subextensions are independently verified.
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
    /// Allow use of floating-point instructions that round to a specified integer width.
Frintts => CodegenDef {
                id: "codegen.frintts",
                scopes: &[Scope::User],
                target_features: &["+frintts"],
                requires: &[Capability::Frint],
                requires_if: &[],
            },
    /// Enable SIMD `I8MM`. If the effective `ISA` for the same component includes `SVE`, this also
    /// permits `SVE` `I8MM` and requires a separate check for that feature.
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
    /// `SVE` `FP32` matrix operations, with code generation prerequisites
    /// for `SVE`/complete `FP16`.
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
    /// `SVE` `FP64` matrix operations, including code generation for `SVE`/complete `FP16`.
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
    /// Normal `BF16`. If the same-side effective `ISA` includes `SVE`, `SVE` `BF16` is also
    /// allowed, subject to additional verification of the corresponding sub-capability.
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
    /// Allow access to architecture random number registers.
Rand => CodegenDef {
                id: "codegen.rand",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+rand"],
                requires: &[Capability::Rng],
                requires_if: &[],
            },
    /// Enable `BTI` instruction; landing pad instrumentation, ELF attributes, and `guarded` page
    /// mappings to be added separately.
Bti => CodegenDef {
                id: "codegen.bti",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+bti"],
                requires: &[Capability::Bti],
                requires_if: &[],
            },
    /// Allow `MTE` instructions, without selecting a `tag` allocation policy or `MTE3`/write-only
    /// checking submodes.
Mte => CodegenDef {
                id: "codegen.mte",
                scopes: &[Scope::Kernel, Scope::User],
                target_features: &["+mte"],
                requires: &[Capability::Mte],
                requires_if: &[],
            },
    /// Allows privileged access to disallowed instructions.
Pan => CodegenDef {
                id: "codegen.pan",
                scopes: &[Scope::Kernel],
                target_features: &["+pan"],
                requires: &[Capability::Pan],
                requires_if: &[],
            },
    /// Allow access to `PMUv3` performance monitoring registers.
Pmuv3 => CodegenDef {
                id: "codegen.pmuv3",
                scopes: &[Scope::Kernel],
                target_features: &["+pmuv3"],
                requires: &[Capability::Pmuv3],
                requires_if: &[],
            },
    /// Allow access to the `RAS` error record registers.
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
                // User ABI has enabled NEON.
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
