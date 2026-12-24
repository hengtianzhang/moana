//! CPU features, errata and mitigations.
//!
//! The status field distinguishes implemented features from design requirements. An entry in
//! this catalog alone does not authorize the build to enable a feature.
//!
//! # Hardware checks
//!
//! Check each required field on every core that can run the task. For encodings other than
//! those listed, consult the architecture specification. Advertise an HWCAP bit only after
//! checking hardware support and enabling the kernel facilities that EL0 needs.
//!
//! # Shared register state
//!
//! - FP and Advanced SIMD share V0–V31, FPCR and FPSR. Extensions that use only these registers
//!   reuse the FPSIMD context. Check each extension separately at boot.
//! - Check SVE before reading `ID_AA64ZFR0_EL1`. Test the specific field even if the base SVE
//!   version is known. Reuse the task's Z, P and FFR state and choose a fixed vector length
//!   supported by every eligible core.
//! - Check SME and access to streaming mode before reading `ID_AA64SMFR0_EL1`. Test each required
//!   field separately. Reuse the task's streaming mode, streaming vector length and ZA state.
//!
//! # Compiler support
//!
//! A user-space `cfg` selects a library implementation or an API contract. It does not enable
//! instruction selection. Check assembly encodings, operands and calling conventions by hand.
//! For vector code, also check intrinsics, vector lengths and calls across streaming modes.
//! Keep ordinary kernel code on the soft-float ABI. The kernel must save and restore extended
//! state itself, regardless of the instruction set enabled for user space.

use crate::catalog::catalog;
use crate::{Capability, Parameter};

/// Implementation status, independent of hardware support.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// Implemented and verified.
    Implemented,
    /// Implementation incomplete. Exclude this entry from executable build plans.
    Unimplemented,
}

/// Implementation requirements and mandatory fixes for the kernel or user space.
#[derive(Clone, Copy, Debug)]
pub struct Implementation {
    /// Name of the associated `bool` constant in the `moana` or `moana_std` configuration trait.
    /// Unimplemented entries cannot be enabled.
    pub constant: Option<&'static str>,
    /// Required instruction set flags. Later arguments must not override them.
    pub target_features: &'static [&'static str],
    /// LLVM backend features enabled by the Rust target specification.
    pub target_spec_features: &'static [&'static str],
    /// Rust `cfg` settings used when compiling the target image and its dependencies.
    pub compile_cfgs: &'static [&'static str],
    /// Final `ELF` link-time fixups to be applied.
    pub linker_fixes: &'static [&'static str],
}

impl Implementation {
    /// No configuration constants, instruction set flags, or linker fixes.
    pub const NONE: Self = Self {
        constant: None,
        target_features: &[],
        target_spec_features: &[],
        compile_cfgs: &[],
        linker_fixes: &[],
    };

    /// Declare only the name of a configuration constant.
    pub const fn constant(name: &'static str) -> Self {
        Self { constant: Some(name), ..Self::NONE }
    }
}

/// Dependencies of a capability, erratum, or security mitigation.
#[derive(Clone, Copy, Debug)]
pub struct CapabilityDef {
    /// Stable catalog identifier.
    pub id: &'static str,
    /// Implementation status.
    pub status: Status,
    /// Prerequisites that must already be selected. The build does not add them automatically.
    pub requires: &'static [Capability],
    /// Entries that cannot be selected simultaneously.
    pub conflicts: &'static [Capability],
    /// Parameters that must be provided.
    pub parameters: &'static [Parameter],
    /// Reject the build if the parameter contract is unknown.
    pub parameters_pending: bool,
    /// Kernel responsibilities.
    pub kernel: Implementation,
    /// User-space responsibilities.
    pub user: Implementation,
}

impl CapabilityDef {
    pub(crate) fn is_workaround(&self) -> bool {
        self.id.starts_with("errata.") || self.id.starts_with("mitigations.")
    }
}

catalog! {
/// Return the build constraints and implementation status of the capability.
pub const fn capability_definition(Capability) -> CapabilityDef;

// HWCAP_FP
// Hardware  ID_AA64PFR0_EL1.FP encodes baseline FP (0b0000), FP with half precision (0b0001)
//           or no FP (0b1111). Firmware must let the kernel control EL0 access.
// Compiler  aarch64-unknown-none includes FP and NEON. No extra flag is needed. LLVM lists
//           fp-armv8, but rustc support for that flag is unconfirmed.
// Kernel    Check FP and ASIMD on each core at startup. Initialize and preallocate each task's
//           FPSIMD context so a switch never allocates. Use dedicated assembly to preserve state
//           across preemption and task switches. Lazy restore would add trap latency.
// User      Build the program and all dependencies for the same floating-point ABI. The kernel
//           enables access and preserves registers.
Fp => CapabilityDef { id: "features.fp", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_ASIMD
// Hardware  ID_AA64PFR0_EL1.AdvSIMD encodes baseline SIMD (0b0000), SIMD with half precision
//           (0b0001) or no SIMD (0b1111). Firmware must allow kernel control of EL0 access.
// Compiler  The user ABI requires NEON. The kernel uses aarch64-unknown-none-softfloat.
// Kernel    Use the same per-task context as HWCAP_FP. Both features are mandatory.
// User      The compiler may vectorize code or emit NEON instructions for intrinsics. Check
//           optional extensions independently before using them.
Asimd => CapabilityDef { id: "features.asimd", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_EVTSTRM
// Hardware  All CPUs capable of running user tasks must support available generic timer event
//           generation functionality, and the counter frequency must match the actual platform
//           configuration. Firmware must let the kernel configure CNTKCTL_EL1 and allow WFE to work
//           as expected in user space. The CPU model alone cannot establish event stream
//           availability. The event stream is generated by counter-triggered edge transitions, with
//           frequency limited by counter frequency and optional divide-down. When using EVNTIS
//           extension to select range, ECV support must also be verified.
// Compiler  The event stream is a timer configuration, not a new instruction set. Neither the
//           kernel nor user space requires a dedicated target-feature for this. WFE is a
//           fundamental AArch64 instruction, usable via assembly or corresponding wrapper
//           functions. Executing WFE alone does not automatically configure periodic event streams.
//           WFET/WFIT maps to separate WFxT extensions and is not included as a compilation option
//           or required dependency.
// Kernel    On each CPU startup, verify the timer frequency and access conditions, configure the
//           EVNTI, EVNTDIR, and EVNTEN bits in CNTKCTL_EL1, and handle EVNTIS according to hardware
//           capability. This follows the meaning of HWCAP_EVTSTRM: select a divide factor based on
//           the actual counter frequency to generate an event stream at approximately 10 kHz.
//           Enabling events at any frequency does not constitute satisfying this advertise. Allow
//           EL0 to use WFE, retain other access controls for timers and counters. Reconfigure upon
//           CPU online or recovery from sleep with lost register state. Before advertising
//           capability, ensure consistent CPU configurations and verify event waiting behavior. No
//           per-task event stream register archiving is required. Periodic events can reduce WFE
//           wait time but also increase wait loop retries and power consumption. Frequency
//           selection must evaluate the costs of both aspects.
// User      WFE can be used in a wait loop, providing periodic recheck opportunities via the event
//           stream. No need to manually configure timers or enable hardware features. WFE may
//           return prematurely or be woken by other events. Upon each return, the waiting condition
//           must be rechecked, and the correct atomic operations and memory ordering must be used.
//           The event cycle does not provide precise timeouts or hard real-time guarantees. Waiting
//           mechanisms not dependent on this event stream do not require enabling this feature.
Evtstrm => CapabilityDef { id: "features.evtstrm", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_AES
// Hardware  All CPUs capable of running the user task must support the AES instructions used. Check
//           ID_AA64ISAR0_EL1.AES: 0b0000 indicates not implemented, 0b0001 indicates AES support,
//           0b0010 indicates additional PMULL support. Other encodings require verification. AES
//           instructions use SIMD registers and require basic SIMD capability along with valid
//           FP/SIMD access privileges. HWCAP_AES does not guarantee PMULL.
// Compiler  The codegen.aes switch overrides both AES and PMULL, thus the compilation strategy
//           requires both capabilities. This does not alter the independent meanings of the two
//           HWCAP flags. Controlled assembly can only use instructions from selected capabilities.
//           The ISA must be restricted for functions/assembly files. Merely setting a capability
//           cfg does not inform the compiler of new instructions.
// Kernel    The target selects this capability via CPU_CAP.has_aes. The kernel performs per-core
//           validation, and halts boot if the capability is missing. Reuse the V0–V31, FPCR, FPSR
//           state management from FP/ASIMD to ensure state isolation during task switching,
//           preemption, and across-core migration. AES requires neither separate per-task register
//           state nor a dedicated enable register. Ordinary softfloat kernel code does not need
//           +aes. State storage is prepped, path switching avoids allocation. When lazy FPSIMD
//           management is used, the exception handling overhead for the first use of a path must
//           still be accounted for.
// User      Organize round function, key expansion, and operation modes using the crypto library,
//           AES intrinsics, or assembly. Enabling instruction sets does not automatically replace
//           software algorithms with hardware AES. User space selects instruction paths via
//           HWCAP_AES, and the running thread must be bound to an FP context. The algorithm
//           implementation still requires validation against known answers to verify correctness
//           and evaluate throughput and latency under specific workloads. Hardware instruction
//           support does not imply that the full algorithm has been correctly implemented.
Aes => CapabilityDef { id: "features.aes", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_PMULL
// Hardware  All CPUs capable of running the user task must support the 64-bit polynomial operand
//           form of PMULL/PMULL2. Check ID_AA64ISAR0_EL1.AES: 0b0010 indicates support for AES and
//           PMULL, 0b0001 indicates only AES, 0b0000 indicates neither. Other encodings require
//           verification. The 8-bit polynomial multiplication of NEON cannot prove the 64-bit form
//           is usable. This implementation uses SIMD registers and requires FP/SIMD access
//           conditions. HWCAP_PMULL and HWCAP_AES respectively indicate polynomial multiplication
//           and AES instruction capabilities. The compiler's shared switch does not alter this
//           distinction.
// Compiler  The codegen.aes switch overrides both AES and PMULL, thus the compilation strategy
//           requires both capabilities. This does not alter the independent meanings of the two
//           HWCAP flags. Controlled assembly can only use instructions from selected capabilities.
//           The ISA must be restricted for functions/assembly files. Merely setting a capability
//           cfg does not inform the compiler of new instructions.
// Kernel    The target selects this capability via CPU_CAP.has_pmull. The kernel performs per-core
//           validation, and halts boot if the capability is missing. Reuse the V0–V31, FPCR, FPSR
//           state management from FP/ASIMD to ensure state isolation during task switching,
//           preemption, and across-core migration. PMULL has no dedicated task register archiving,
//           nor does it require a separate PMULL enable register. No additional +aes is needed in
//           the regular softfloat kernel code. State storage is prepped, path switching avoids
//           allocation. When lazy FPSIMD management is used, the exception handling overhead for
//           the first use of a path must still be accounted for.
// User      Use the crypto library, polynomial multiplication intrinsics, or assembly with
//           PMULL/PMULL2. Full GHASH algorithm requires software-based block processing and
//           polynomial reduction. Ordinary integer multiplication is not carry-less multiplication.
//           Enabling this compile feature does not automatically replace any software algorithm
//           with PMULL, nor does it automatically perform AES encryption or decryption. User space
//           selects instruction paths via HWCAP_PMULL, and running threads must be bound to FP
//           context. The algorithm implementation must be verified for correctness using known
//           answers, and throughput and latency under specific workloads must be measured. The
//           availability of instructions does not imply complete algorithm validation.
Pmull => CapabilityDef { id: "features.pmull", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_SHA1
// Hardware  ID_AA64ISAR0_EL1.SHA1 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Kernel    The target selects this capability via CPU_CAP.has_sha1. The kernel performs per-core
//           validation, and boot stops if the capability is missing. Reuse FPSIMD's V0–V31,
//           FPCR/FPSR save and restore.
// User      Implement SHA-1 compression rounds using SHA1C/SHA1P/SHA1M, SHA1H, and message
//           extension instructions. Padding, block processing, and final digest computation remain
//           handled in software.
Sha1 => CapabilityDef { id: "features.sha1", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_SHA2
// Hardware  ID_AA64ISAR0_EL1.SHA2 shall be 0b0001 or 0b0010. Enable FP/ASIMD access and preserve
//           FPSIMD state on task switches.
// Kernel    The target selects this capability via CPU_CAP.has_sha2. The kernel performs per-core
//           validation, and boot stops if the capability is missing. Reuse FPSIMD's V0–V31,
//           FPCR/FPSR save and restore.
// User      Implement SHA-256 compression and message expansion using SHA256H/SHA256H2,
//           SHA256SU0/SHA256SU1. Input block processing and full digest computation remain handled
//           in software.
Sha2 => CapabilityDef { id: "features.sha2", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_CRC32
// Hardware  ID_AA64ISAR0_EL1.CRC32 is 0b0001.
// Kernel    No new task state required. Entry to the +crc compilation path occurs only after CRC32
//           field validation at startup.
// User      Byte, half-word, word, and double-word update instructions using CRC32/CRC32C. Initial
//           value, final XOR, and block rules are determined by the protocol implementation.
Crc32 => CapabilityDef { id: "features.crc32", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CRC32"), user: Implementation::NONE },

// HWCAP_ATOMICS
// Hardware  ID_AA64ISAR0_EL1.Atomic is 0b0010 or 0b0011.
// Kernel    No need to add new task registers. Verify hardware support for LSE before running
//           atomic code, and inspect shared memory types, alignment, and atomic width.
// User      Achieve synchronization via atomic APIs or verified LSE assembly, correctly selecting
//           acquire/release memory orders. LSE does not replace locking protocols and does not
//           guarantee contention-free operation.
Atomics => CapabilityDef { id: "features.atomics", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ATOMICS"), user: Implementation::NONE },

// HWCAP_FPHP
// Hardware  Verify per-core that ID_AA64PFR0_EL1.FP == 0b0001 at boot time. Enable FP/ASIMD access
//           and preserve FPSIMD state on task switches.
// Kernel    Verify hardware using CPU_CAP.has_fphp. The root task advertises startup information
//           via HWCAP_FPHP. Thread reuse of FPSIMD V0–V31, FPCR/FPSR save and restore. Regular
//           kernel code retains softfloat.
// User      Use scalar half-precision floating-point operations. Verify rounding, denormal numbers,
//           and exception behavior. Do not assume that basic FP support implies FP16 operation
//           support.
Fphp => CapabilityDef { id: "features.fphp", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_ASIMDHP
// Hardware  Verify per-core that ID_AA64PFR0_EL1.AdvSIMD == 0b0001 at boot time. Enable FP/ASIMD
//           access and preserve FPSIMD state on task switches.
// Kernel    Check hardware using CPU_CAP.has_asimdhp. The root task startup information is
//           advertised via HWCAP_ASIMDHP. Thread reuse of FPSIMD V0–V31, FPCR/FPSR save and
//           restore. Regular kernel code retains softfloat.
// User      Use half-precision floating-point vector operations. Each lane's precision, rounding,
//           and exception behavior conforms to the FP16 instruction definition.
Asimdhp => CapabilityDef { id: "features.asimdhp", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_ASIMDRDM
// Hardware  Verify per-core that ID_AA64ISAR0_EL1.RDM == 0b0001 during startup. Enable FP/ASIMD
//           access and preserve FPSIMD state on task switches.
// Kernel    Check hardware using CPU_CAP.has_asimdrdm. The root task's startup information is
//           advertised via HWCAP_ASIMDRDM. Thread reuse of FPSIMD V0–V31, FPCR/FPSR save and
//           restore. Regular kernel code retains softfloat.
// User      Use SQRDMLAH/SQRDMLSH-style round-and-saturate multiply-accumulate instructions. Verify
//           fixed-point scaling, saturation boundaries, and FPSR.QC state.
Asimdrdm => CapabilityDef { id: "features.asimdrdm", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_JSCVT
// Hardware  ID_AA64ISAR1_EL1.JSCVT is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Implement the specified floating-point to integer conversion semantics via FJCVTZS. It
//           serves specific JavaScript numeric conversion rules and does not replace all general
//           floating-point conversions.
Jscvt => CapabilityDef { id: "features.jscvt", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_JSCVT"), user: Implementation::constant("FPSIMD_JSCVT") },

// HWCAP_FCMA
// Hardware  ID_AA64ISAR1_EL1.FCMA is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Implement complex multiply-accumulate and add operations using FCMLA/FCADD
//           instructions. Software manages real/imaginary part ordering and rotation parameters.
Fcma => CapabilityDef { id: "features.fcma", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FCMA"), user: Implementation::constant("FPSIMD_FCMA") },

// HWCAP_LRCPC
// Hardware  During boot, verify per-core ID_AA64ISAR1_EL1.LRCPC. Level 1, 2, and 3 all support
//           LDAPR.
// Kernel    Verify hardware using CPU_CAP.has_lrcpc. The root task's startup information is
//           advertised via HWCAP_LRCPC.
// User      When using RCpc acquire load, adhere to its propagation and ordering semantics.
//           Arbitrary RCsc sequences cannot be mechanically replaced with weaker sequences.
Lrcpc => CapabilityDef { id: "features.lrcpc", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_DCPOP
// Hardware  ID_AA64ISAR1_EL1.DPB must be 0b0001 or 0b0010.
// Kernel    At boot time, verify CPU_CAP.has_dcpop, set SCTLR_EL1.UCI to enable user execution of
//           DC CVAP, and have the root task advertise HWCAP_DCPOP.
// User      User verifies HWCAP_DCPOP, performs DC CVAP on mapped addresses, and uses a completion
//           barrier. The persistence scope of physical regions is determined by the platform.
Dcpop => CapabilityDef { id: "features.dcpop", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_SHA3
// Hardware  ID_AA64ISAR0_EL1.SHA3 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Construct SHA-3/Keccak operations using instructions such as EOR3, RAX1, XAR, BCAX,
//           etc.. Round constants, state permutations, and padding rules are managed by the
//           algorithm implementation.
Sha3 => CapabilityDef { id: "features.sha3", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SHA3"), user: Implementation::constant("FPSIMD_SHA3") },

// HWCAP_SM3
// Hardware  ID_AA64ISAR0_EL1.SM3 must be 0b0001. Enable FP/ASIMD access and preserve FPSIMD state
//           on task switches.
// User      Organize SM3 hash computation using dedicated SM3 rotation and message extension
//           instructions. Complete block processing and padding rules are still implemented in
//           software.
Sm3 => CapabilityDef { id: "features.sm3", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SM3"), user: Implementation::constant("FPSIMD_SM3") },

// HWCAP_SM4
// Hardware  ID_AA64ISAR0_EL1.SM4 must be 0b0001. Enable FP/ASIMD access and preserve FPSIMD state
//           on task switches.
// User      Organize SM4 round computation and key expansion using SM4E and SM4EKEY. Mode handling
//           and buffer processing remain the responsibility of the cryptographic library.
Sm4 => CapabilityDef { id: "features.sm4", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SM4"), user: Implementation::constant("FPSIMD_SM4") },

// HWCAP_ASIMDDP
// Hardware  Verify per-core that ID_AA64ISAR0_EL1.DP == 0b0001 at boot time. Enable FP/ASIMD access
//           and preserve FPSIMD state on task switches.
// Kernel    Verify hardware using CPU_CAP.has_asimddp. The root task advertises startup information
//           via HWCAP_ASIMDDP. Thread reuse of FPSIMD V0–V31, FPCR/FPSR save and restore. Regular
//           kernel code retains softfloat.
// User      Perform SDOT/UDOT dot products on byte elements and accumulate into wider integer
//           elements. Verify signedness, accumulation width, and overflow semantics.
Asimddp => CapabilityDef { id: "features.asimddp", status: Status::Implemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// HWCAP_SHA512
// Hardware  ID_AA64ISAR0_EL1.SHA2 is 0b0010. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Implement SHA-512 compression and message expansion using SHA512H/SHA512H2,
//           SHA512SU0/SHA512SU1. Availability cannot be determined solely by support for SHA-256.
Sha512 => CapabilityDef { id: "features.sha512", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SHA512"), user: Implementation::constant("FPSIMD_SHA512") },

// HWCAP_SVE
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001. Must also verify firmware's access authorization for
//           EL1/EL0 and supported vector length. The ID field alone is insufficient to run user
//           code.
// Compiler  When the compiler enables SVE, it requires full FP16 support, and the code generation
//           strategy performs additional validation for two classes of FP16 capabilities.
//           Controlled SVE assembly must restrict the actual instructions used. Any function or
//           file compiled with +sve must satisfy the same complete FP16 constraints. User
//           compilation parameters are not passed to the normal kernel softfloat code. Vector
//           length assumptions, function ABI, and intrinsic/assembly must still be verified.
// Kernel    Check each CPU's SVE and available VL, configure CPACR_EL1.ZEN, ZCR_EL1. Save for
//           tasks: Z0–Z31, P0–P15, FFR, FPCR/FPSR, and VL control. V register and Z low bits
//           overlap. Must maintain a consistent state. The core team must provide sve-vl-bits.
//           After configuring ZCR_EL1, verify per-core that the actual VL matches the configured
//           value. Reserve context with fixed VL. Avoid temporary allocation during path switching.
//           The shared vector storage area with SME must cover the required length for both modes.
// User      Generate predicate vector loops with actual VL, handling tail elements and first-fault
//           reads. Across function calls adheres to the selected SVE ABI, without assuming VL is
//           always 128-bit.
Sve => CapabilityDef { id: "features.sve", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[Parameter::SveVlBits], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE"), user: Implementation::constant("FPSIMD_SVE") },

// HWCAP_ASIMDFHM
// Hardware  ID_AA64ISAR0_EL1.FHM is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Vector multiply-accumulate or multiply-subtract instructions using half-precision
//           inputs and single-precision accumulation. Do not use full half-precision intermediate
//           results to substitute for mixed-precision semantics.
Asimdfhm => CapabilityDef { id: "features.asimdfhm", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_ASIMDFHM"), user: Implementation::constant("FPSIMD_ASIMDFHM") },

// HWCAP_DIT
// Hardware  ID_AA64PFR0_EL1.DIT is 0b0001. All other fields must be confirmed according to
//           specification.
// Kernel    Verify and initialize PSTATE.DIT based on cfg, maintaining task isolation via exception
//           return state. Define DIT policies for kernel entry and user tasks.
// User      Control DIT under kernel conventions. Ensures coverage of specific data-dependent
//           timing for architecture-defined instructions, without encompassing cache, memory access
//           patterns, or full algorithm side-channel analysis.
Dit => CapabilityDef { id: "features.dit", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DIT"), user: Implementation::constant("DIT") },

// HWCAP_USCAT
// Hardware  ID_AA64MMFR2_EL1.AT is 0b0001.
// Compiler  rustc reports +lse2 as unstable. Leave it out of the build flags.
// Kernel    Verify AT/LSE2 with this cfg. Enhanced atomicity is only guaranteed if access sizes,
//           boundaries, and Normal memory conditions match the architecture specifications.
// User      Hand-written synchronized code must individually satisfy access conditions. This does
//           not provide atomicity for all unaligned load/store operations, nor does it lift
//           language-level data race restrictions.
Uscat => CapabilityDef { id: "features.uscat", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("USCAT"), user: Implementation::constant("USCAT") },

// HWCAP_ILRCPC
// Hardware  ID_AA64ISAR1_EL1.LRCPC must be 0b0010 or 0b0011.
// Kernel    Validate LRCPC's enhanced level on the base RCpc core. Inspect offsetted accesses,
//           address exceptions, and required memory ordering, with no new task state.
// User      Use acquire/release forms with immediate-offset addressing such as LDAPUR/STLUR. The
//           effective address and width must satisfy instruction constraints.
Ilrcpc => CapabilityDef { id: "features.ilrcpc", status: Status::Unimplemented,
 requires: &[Capability::Lrcpc], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ILRCPC"), user: Implementation::constant("ILRCPC") },

// HWCAP_FLAGM
// Hardware  ID_AA64ISAR0_EL1.TS is 0b0001 or 0b0010.
// Kernel    Check the TS field based on this cfg. NZCV is already part of the normal exception
//           context and has no additional save area.
// User      Use CFINV, RMIF, SETF8/SETF16, and other operations to conditionally modify flags.
//           Inline assembly correctly declares the condition codes being modified.
Flagm => CapabilityDef { id: "features.flagm", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FLAGM"), user: Implementation::constant("FLAGM") },

// HWCAP_SSBS
// Hardware  ID_AA64PFR1_EL1.SSBS is 0b0010. All other fields must be verified according to
//           specification.
// Kernel    Validate the level of SSBS that can be directly controlled, initialize task PSTATE.SSBS
//           and exception entry policies. Apply SSBS updates to synchronized errata and maintain
//           switch semantics.
// User      Control speculation-based store bypass restrictions according to kernel policies. The
//           meaning, overhead, and applicable vulnerability scope of control bits must align with
//           the specific mitigation scheme.
Ssbs => CapabilityDef { id: "features.ssbs", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("SSBS"), user: Implementation::constant("SSBS") },

// HWCAP_SB
// Hardware  ID_AA64ISAR1_EL1.SB is 0b0001.
// Kernel    After verifying SB, emit a barrier at audited speculative boundaries. It does not alter
//           task state, and the placement remains determined by the specific mitigation algorithm.
// User      Use SB in sequences where speculation execution must be limited. It does not replace
//           regular memory ordering barriers or eliminate all side-channel vulnerabilities.
Sb => CapabilityDef { id: "features.sb", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("SB"), user: Implementation::constant("SB") },

// HWCAP_PACA
// Hardware  Check per-core the address authentication algorithms and levels in
//           ID_AA64ISAR1_EL1.APA/API or ID_AA64ISAR2_EL1.APA3. Firmware must allow EL1 to manage
//           authentication controls and keys. Distinguish QARMA3, QARMA5, and algorithm-defined
//           implementations. Cross-core execution must adhere to the same algorithm and associated
//           parameter specifications, and must not merely verify the existence of any PAC
//           algorithm.
// Compiler  branch-protection=pac-ret is a separately validated instrumentation candidate. Merged
//           with other branch-protection options into a unified strategy, not output directly here.
//           Verify ELF attributes, assembly boundaries, and linker-generated stubs. ISA switches do
//           not replace instrumentation.
// Kernel    Check address authentication algorithm and cross-core compatibility, enable address
//           authentication in SCTLR_EL1. Initialize and isolate APIA/APIB/APDA/APDB keys, handle
//           task switching. Capability switches are not established. Specific platform algorithm
//           constraints and their parameters remain to be defined. Algorithm compatibility must be
//           verified during task migration. The kernel key must be established before the first
//           segment's signed code and must not be shared with user tasks.
// User      Follow a unified ABI signature and authenticate code/data pointers. Enforce pointer
//           tags, VA bitwidth, and key lifecycle. Address space protection return requires compiler
//           instrumentation and assembly entrypoint support. All components receiving signed
//           pointer arguments adhere to a unified algorithm convention and cannot directly reuse
//           signed pointers across incompatible algorithms.
Paca => CapabilityDef { id: "features.paca", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: true, kernel: Implementation::constant("PACA"), user: Implementation::constant("PACA") },

// HWCAP_PACG
// Hardware  Check per-core the general-purpose authentication algorithms in
//           ID_AA64ISAR1_EL1.GPA/GPI or ID_AA64ISAR2_EL1.GPA3. Firmware must allow EL1 to manage
//           APGA keys, and cross-core algorithm compatibility is required. Distinguish QARMA3,
//           QARMA5, and algorithm-defined implementations. All runnable CPUs must satisfy the
//           common algorithm and associated parameter specifications.
// Kernel    Check generic authentication algorithms and cross-core compatibility, initialize and
//           isolate APGAKey_EL1, store and restore task keys. The kernel establishes an independent
//           key lifecycle during usage. Algorithm compatibility checking is a necessary
//           implementation of this capability to prevent inconsistent authentication code
//           verification results after migration. Specific platform algorithm constraint parameters
//           are yet to be defined and no separate capability switch is provided.
// User      Construct an authentication tag using PACGA and rely on the protocol for comparison,
//           storage, and replay protection. Algorithm compatibility, key ownership, and
//           authentication data layout must be explicitly defined. Components using PACGA adhere to
//           the same key and algorithm lifecycle conventions and include no independent algorithm
//           selection instruction switches outside this capability.
Pacg => CapabilityDef { id: "features.pacg", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: true, kernel: Implementation::constant("PACG"), user: Implementation::constant("PACG") },

// HWCAP_GCS
// Hardware  ID_AA64PFR1_EL1.GCS is 0b0001. All other encodings must be confirmed according to
//           specifications.
// Compiler  LLVM calls this +gcs. Check rustc support before passing it as a flag. Verify GCS
//           ELF/call convention support. Adapt loader/stack startup code, specific toolchain
//           interface pending validation.
// Kernel    Allocate and protect the control stack. Configure controls and pointers such as
//           GCSCRE0_EL1 and GCSPR_EL0. Handle task creation, context switches, teardown, bounds
//           violations, and return address mismatches. The control stack space must be
//           pre-allocated to avoid allocation during hot path execution.
// User      The program, library, and loader adhere to the GCS call and return protocol. Handle
//           thread startup, non-local jumps, exception unwinding, and coroutine stack switching,
//           and must not arbitrarily modify the control stack.
Gcs => CapabilityDef { id: "features.gcs", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GCS"), user: Implementation::constant("GCS") },

// HWCAP_CMPBR
// Hardware  ID_AA64ISAR2_EL1.CSSC is 0b0010.
// Compiler  LLVM calls this +cmpbr. Check rustc support before passing it as a flag.
// Kernel    Verify CSSC's comparison branch extension level. Uses general-purpose registers and
//           control flow, with no additional task state.
// User      Use comparison and branch forms to shorten instruction sequences, respecting immediate
//           value, register width, and branch distance limits.
Cmpbr => CapabilityDef { id: "features.cmpbr", status: Status::Unimplemented,
 requires: &[Capability::Cssc], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CMPBR"), user: Implementation::constant("CMPBR") },

// HWCAP_FPRCVT
// Hardware  ID_AA64ISAR3_EL1.FPRCVT is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  LLVM calls this +fprcvt. Check rustc support before passing it as a flag.
// User      When using the new floating-point conversion instructions, verify source/destination
//           formats, rounding, overflow, and exception semantics. The existence of this extension
//           cannot be inferred from the base floating-point capability.
Fprcvt => CapabilityDef { id: "features.fprcvt", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FPRCVT"), user: Implementation::constant("FPSIMD_FPRCVT") },

// HWCAP_F8MM8
// Hardware  ID_AA64FPFR0_EL1.F8MM8 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  LLVM calls this +f8f32mm. Check rustc support before passing it as a flag.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Matrix multiply instruction using FP8 inputs and FP32 accumulation, verify matrix block
//           layout, FP8 format, and FPMR mode. The operations and format entries must be selected.
//           The kernel must preserve FPMR, and ordinary kernel code does not enable FP8 instruction
//           generation.
F8mm8 => CapabilityDef { id: "features.f8mm8", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8MM8"), user: Implementation::constant("FPSIMD_F8MM8") },

// HWCAP_F8MM4
// Hardware  ID_AA64FPFR0_EL1.F8MM4 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  LLVM calls this +f8f16mm. Check rustc support before passing it as a flag.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Matrix multiply instruction using FP8 inputs and FP16 accumulation, verify matrix block
//           layout, FP8 format, and FPMR mode. The operations and format entries must be selected.
//           The kernel must preserve FPMR, and ordinary kernel code does not enable FP8 instruction
//           generation.
F8mm4 => CapabilityDef { id: "features.f8mm4", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8MM4"), user: Implementation::constant("FPSIMD_F8MM4") },

// HWCAP_SVE_F16MM
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.F16MM is 0b0001.
// Compiler  LLVM calls this +sve-f16f32mm. Check rustc support before passing it as a flag.
// User      Use SVE half-precision matrix inputs and single-precision accumulation matrix multiply
//           instructions, verify input ordering, VL, and output precision.
SveF16mm => CapabilityDef { id: "features.sve_f16mm", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_F16MM"), user: Implementation::constant("FPSIMD_SVE_F16MM") },

// HWCAP_SVE_ELTPERM
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.ELTPERM is 0b0001.
// User      Using SVE element permutation extensions, verify element width, index ranges, and
//           cross-vector rearrangement rules on a per-instruction basis.
SveEltperm => CapabilityDef { id: "features.sve_eltperm", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_ELTPERM"), user: Implementation::constant("FPSIMD_SVE_ELTPERM") },

// HWCAP_SVE_AES2
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.AES is 0b0011.
// Compiler  LLVM calls this +sve-aes2. Check rustc support before passing it as a flag.
// User      Use multi-vector AES/PMULL instructions and satisfy register grouping constraints.
//           Basic SVE AES support is insufficient to demonstrate this level.
SveAes2 => CapabilityDef { id: "features.sve_aes2", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_AES2"), user: Implementation::constant("FPSIMD_SVE_AES2") },

// HWCAP_SVE_BFSCALE
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.B16B16 is 0b0010.
// Compiler  LLVM calls this +sve-bfscale. Check rustc support before passing it as a flag.
// User      Scale operations using BF16: verify exponent scaling, special values, and rounding
//           semantics. Requires fundamental support for non-widened BF16.
SveBfscale => CapabilityDef { id: "features.sve_bfscale", status: Status::Unimplemented,
 requires: &[Capability::SveB16b16], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_BFSCALE"), user: Implementation::constant("FPSIMD_SVE_BFSCALE") },

// HWCAP_SVE2P2
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.SVEver is 0b0011.
// Compiler  LLVM calls this +sve2p2. Check rustc support before passing it as a flag.
// User      When using SVE 2.2 new instructions, verify the exact encoding and operand constraints.
//           The presence of all optional cipher, matrix subextensions cannot be inferred from the
//           version number.
Sve2p2 => CapabilityDef { id: "features.sve2p2", status: Status::Unimplemented,
 requires: &[Capability::Sve2p1], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE2P2"), user: Implementation::constant("FPSIMD_SVE2P2") },

// HWCAP_SME2P2
// Hardware  ID_AA64SMFR0_EL1.SMEver must be 0b0011.
// Compiler  LLVM calls this +sme2p2. Check rustc support before passing it as a flag.
// User      Use SME 2.2 new instructions, validate mode and operand constraints. Version support
//           does not equal availability of all FP8, cryptography, or sparse matrix subextensions.
Sme2p2 => CapabilityDef { id: "features.sme2p2", status: Status::Unimplemented,
 requires: &[Capability::Sme2p1], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME2P2"), user: Implementation::constant("FPSIMD_SME2P2") },

// HWCAP_SME_SBITPERM
// Hardware  ID_AA64SMFR0_EL1.SBitPerm is 0b0001.
// Compiler  LLVM calls this +ssve-bitperm. Check rustc support before passing it as a flag.
// User      Use bit-permute instructions in streaming mode. Non-streaming SVE bit-permute
//           capability is validated separately.
SmeSbitperm => CapabilityDef { id: "features.sme_sbitperm", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SBITPERM"), user: Implementation::constant("FPSIMD_SME_SBITPERM") },

// HWCAP_SME_AES
// Hardware  ID_AA64SMFR0_EL1.AES shall be 0b0001.
// Compiler  LLVM calls this +ssve-aes. Check rustc support before passing it as a flag.
// User      When using AES instructions in streaming mode, check register grouping and mode.
//           Ordinary ASIMD or SVE AES feature flags cannot establish support for streaming mode.
SmeAes => CapabilityDef { id: "features.sme_aes", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_AES"), user: Implementation::constant("FPSIMD_SME_AES") },

// HWCAP_SME_SFEXPA
// Hardware  ID_AA64SMFR0_EL1.SFEXPA is 0b0001. All other encodings must be confirmed according to
//           specifications.
// Compiler  LLVM calls this +ssve-fexpa. Check rustc support before passing it as a flag.
// User      Use exponential approximation instructions in streaming mode, designing subsequent
//           computations based on their approximation error and input range.
SmeSfexpa => CapabilityDef { id: "features.sme_sfexpa", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SFEXPA"), user: Implementation::constant("FPSIMD_SME_SFEXPA") },

// HWCAP_SME_STMOP
// Hardware  ID_AA64SMFR0_EL1.STMOP is 0b0001.
// Compiler  LLVM calls this +sme-tmop. Check rustc support before passing it as a flag.
// User      Use structured sparse outer-product instructions, with encoded sparse metadata, input
//           permutation, and ZA update regions as specified.
SmeStmop => CapabilityDef { id: "features.sme_stmop", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_STMOP"), user: Implementation::constant("FPSIMD_SME_STMOP") },

// HWCAP_SME_SMOP4
// Hardware  ID_AA64SMFR0_EL1.SMOP4 is 0b0001.
// Compiler  LLVM calls this +sme-mop4. Check rustc support before passing it as a flag.
// User      Use the outer product of quarter-tile data, select the correct ZA region and data
//           layout via instruction, to avoid overwriting other accumulation results.
SmeSmop4 => CapabilityDef { id: "features.sme_smop4", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SMOP4"), user: Implementation::constant("FPSIMD_SME_SMOP4") },

// HWCAP2_DCPODP
// Hardware  ID_AA64ISAR1_EL1.DPB is 0b0010.
// Kernel    Validate deeper PoDP support and platform guarantees for core persistence maintenance,
//           configure DC CVADP access permissions and necessary exception handling.
// User      DC CVADP to deep persistent point and execute protocol-required barrier. The
//           persistence scope must be guaranteed jointly by the platform's storage and power
//           domains.
Dcpodp => CapabilityDef { id: "features.dcpodp", status: Status::Unimplemented,
 requires: &[Capability::Dcpop], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DCPODP"), user: Implementation::constant("DCPODP") },

// HWCAP2_SVE2
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.SVEver is 0b0001/0b0010/0b0011.
// User      Integer, fixed-point, and permutation instructions added by SVE2. Optional SVE
//           extensions such as AES, PMULL, SHA3, and SM4 are selected independently.
Sve2 => CapabilityDef { id: "features.sve2", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE2"), user: Implementation::constant("FPSIMD_SVE2") },

// HWCAP2_SVEAES
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.AES is 0b0001/0b0010/0b0011.
// Compiler  LLVM calls this +sve-aes. Check rustc support before passing it as a flag. SVE-AES
//           associates AES and PMULL capabilities. When enabled in the future, both related
//           sublevels must be verified simultaneously, not just based on basic AES support.
// User      Use SVE-based AES round operations. Full key expansion, round scheduling, and working
//           modes are implemented by the cryptography library, with PMULL128 used for additional
//           verification.
Sveaes => CapabilityDef { id: "features.sveaes", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEAES"), user: Implementation::constant("FPSIMD_SVEAES") },

// HWCAP2_SVEPMULL
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.AES is 0b0010/0b0011.
// Compiler  LLVM calls this +sve-aes. Check rustc support before passing it as a flag. SVE-AES
//           associates AES and PMULL capabilities. When enabled in the future, both related
//           sublevels must be verified simultaneously, not just based on basic AES support.
// User      Construct GHASH and similar algorithms using 64×64→128-bit polynomial multiplication
//           with SVE. Separate from regular integer multiplication and narrower polynomial forms.
Svepmull => CapabilityDef { id: "features.svepmull", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEPMULL"), user: Implementation::constant("FPSIMD_SVEPMULL") },

// HWCAP2_SVEBITPERM
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.BitPerm is 0b0001.
// Compiler  LLVM calls this +sve-bitperm. Check rustc support before passing it as a flag.
// User      Use BDEP/BEXT/BGRP bit-rearrangement instructions with explicit bit-select masks and
//           per-element bit-order semantics.
Svebitperm => CapabilityDef { id: "features.svebitperm", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEBITPERM"), user: Implementation::constant("FPSIMD_SVEBITPERM") },

// HWCAP2_SVESHA3
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.SHA3 is 0b0001.
// Compiler  LLVM calls this +sve-sha3. Check rustc support before passing it as a flag. The LLVM
//           sve-sha3 still depends on the regular sha3 switch. When integrating in the future,
//           verify the complete compilation constraints for regular SHA-3/SHA-512 and their implied
//           capabilities. Dependencies between compiler flags do not alter the hardware meaning of
//           HWCAP2_SVESHA3. Support for SHA-512 dedicated instructions cannot be guaranteed based
//           on this.
// User      Organize Keccak operations using SVE SHA-3 auxiliary instructions like RAX1. The state
//           layout, padding, and final digest are still implemented in software. HWCAP2_SVESHA3
//           does not guarantee support for dedicated SHA-512 instructions. Those instructions also
//           require the features.sha512 capability constraints to be met.
Svesha3 => CapabilityDef { id: "features.svesha3", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVESHA3"), user: Implementation::constant("FPSIMD_SVESHA3") },

// HWCAP2_SVESM4
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.SM4 is 0b0001.
// Compiler  LLVM calls this +sve-sm4. Check rustc support before passing it as a flag.
// User      SM4 rotation and key scheduling instructions using SVE. Parallel groups organized
//           according to actual VL, work mode still managed by the crypto library.
Svesm4 => CapabilityDef { id: "features.svesm4", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVESM4"), user: Implementation::constant("FPSIMD_SVESM4") },

// HWCAP2_FLAGM2
// Hardware  ID_AA64ISAR0_EL1.TS is 0b0010.
// Compiler  rustc reports +flagm2 as unstable. Leave it out of the build flags.
// Kernel    Verify TS's FLAGM2 level. AXFLAG/XAFLAG modification's NZCV is preserved as in normal
//           exception context.
// User      Convert floating-point comparison condition flags using AXFLAG/XAFLAG. Explicitly map
//           input flags to output predicates, not as a general replacement for ordinary
//           comparisons.
Flagm2 => CapabilityDef { id: "features.flagm2", status: Status::Unimplemented,
 requires: &[Capability::Flagm], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FLAGM2"), user: Implementation::constant("FLAGM2") },

// HWCAP2_FRINT
// Hardware  ID_AA64ISAR1_EL1.FRINTTS is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Use floating-point round instructions constrained by 32/64-bit integer range. Select
//           whether to generate floating-point exceptions and validate out-of-bounds results.
Frint => CapabilityDef { id: "features.frint", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FRINT"), user: Implementation::constant("FPSIMD_FRINT") },

// HWCAP2_SVEI8MM
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.I8MM is 0b0001.
// User      Use SVE integer matrix multiply instructions to verify input signedness, per-segment
//           matrix layout, and accumulation width. Ordinary ASIMD I8MM requires independent
//           validation.
Svei8mm => CapabilityDef { id: "features.svei8mm", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEI8MM"), user: Implementation::constant("FPSIMD_SVEI8MM") },

// HWCAP2_SVEF32MM
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.F32MM is 0b0001.
// User      SVE-based single-precision matrix multiply-accumulate, with matrix block arrangement as
//           per instruction specification and accumulation error evaluation. Standard SVE
//           floating-point multiply-accumulate cannot establish the existence of this feature.
Svef32mm => CapabilityDef { id: "features.svef32mm", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEF32MM"), user: Implementation::constant("FPSIMD_SVEF32MM") },

// HWCAP2_SVEF64MM
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.F64MM is 0b0001.
// User      Double-precision matrix multiply-accumulate using SVE, organized by specified block
//           layouts and VL. Measure register pressure and accumulation error.
Svef64mm => CapabilityDef { id: "features.svef64mm", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEF64MM"), user: Implementation::constant("FPSIMD_SVEF64MM") },

// HWCAP2_SVEBF16
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.BF16 is 0b0001/0b0010.
// User      Use SVE-based BF16 conversion, dot product, and matrix operations with matched BF16
//           data layout and accumulation precision. Ordinary FP16 must not be used.
Svebf16 => CapabilityDef { id: "features.svebf16", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVEBF16"), user: Implementation::constant("FPSIMD_SVEBF16") },

// HWCAP2_I8MM
// Hardware  ID_AA64ISAR1_EL1.I8MM must be 0b0001. Enable FP/ASIMD access and preserve FPSIMD state
//           on task switches.
// User      Use integer matrix multiply and related dot-product instructions, explicitly specifying
//           input signedness, matrix layout, and accumulation width. Standard matrix code does not
//           guarantee automatic use of these instructions.
I8mm => CapabilityDef { id: "features.i8mm", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_I8MM"), user: Implementation::constant("FPSIMD_I8MM") },

// HWCAP2_BF16
// Hardware  ID_AA64ISAR1_EL1.BF16 shall be 0b0001 or 0b0010. Enable FP/ASIMD access and preserve
//           FPSIMD state on task switches.
// User      Use BF16 conversion, dot product, or matrix multiply instructions. The exponent and
//           mantissa ranges of BF16 differ from IEEE half precision, and data layout and error
//           budget must be aligned.
Bf16 => CapabilityDef { id: "features.bf16", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_BF16"), user: Implementation::constant("FPSIMD_BF16") },

// HWCAP2_DGH
// Hardware  ID_AA64ISAR1_EL1.DGH is 0b0001.
// Kernel    Verify DGH capability and issue a warning at the location specified by the device
//           protocol. No new task state required, cannot remove necessary DMB/DSB.
// User      Use DGH at memory access boundaries that allow aggregation, limiting the scope of data
//           aggregation. It is not a general-purpose completion or ordering barrier.
Dgh => CapabilityDef { id: "features.dgh", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("DGH"), user: Implementation::constant("DGH") },

// HWCAP2_RNG
// Hardware  ID_AA64ISAR0_EL1.RNDR is 0b0001.
// Kernel    Validate RNDR/RNDRRS and firmware access policies. Implement failure state handling and
//           bounded retries, clearly define behavior when entropy source is unavailable, without
//           introducing new task states.
// User      Read the RNDR/RNDRRS output and verify the success flag. Do not treat failure results
//           as random numbers. The secure random interface still requires full entropy management
//           and CSPRNG policies.
Rng => CapabilityDef { id: "features.rng", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RNG"), user: Implementation::constant("RNG") },

// HWCAP2_BTI
// Hardware  ID_AA64PFR1_EL1.BT is 0b0001.
// Compiler  branch-protection=bti is a separately validated instrumentation candidate. When
//           combined with other branch-protection options, it is unified into a single policy and
//           is not output directly. Preserve/verify GNU properties and entry/PLT/veneer. The Moana
//           loader must either consume them or adopt an equivalent fixed contract.
// Kernel    Validate BTI, configure the guarded attribute and associated controls for execution
//           mappings. Loader verifies ELF GNU properties to ensure exception entry points, indirect
//           jump targets, and hand-written assembly have valid landing pads.
// User      Generate BTI for indirect calls/branches according to ABI. All components including
//           libraries, PLT, veneer, and assembly must be consistent. Enabling only the ISA
//           parameter does not automatically protect all code.
Bti => CapabilityDef { id: "features.bti", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("BTI"), user: Implementation::constant("BTI") },

// HWCAP2_MTE
// Hardware  ID_AA64PFR1_EL1.MTE must be 0b0010 or 0b0011.
// Compiler  If static data tagging/compiler instrumentation is chosen, the linking layout and
//           runtime library must jointly support it. Pure manual tagging has no dedicated fix.
// Kernel    Validate at least tag-checking MTE levels, establish Tagged Normal mappings and access
//           control. Initialize and clear allocation tags during memory allocation/reuse, manage
//           GCR_EL1, RGSR_EL1, and related fault states, handle synchronous/asynchronous exceptions
//           and task ownership.
// User      By running library allocation with tagged pointers and memory, ensure the logical tag
//           matches the allocation tag. Select check mode and handle errors, ordinary compilation
//           does not automatically assign correct tags to pointer accesses.
Mte => CapabilityDef { id: "features.mte", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE"), user: Implementation::constant("MTE") },

// HWCAP2_ECV
// Hardware  ID_AA64MMFR0_EL1.ECV shall be 0b0001 or 0b0010.
// Compiler  rustc reports +ecv as unstable. Leave it out of the build flags.
// Kernel    Validate ECV level and counter authorization, providing a self-synchronized read path
//           for CNTVCTSS_EL0/CNTPCTSS_EL0. Counter frequency, offset, and cross-core continuity
//           remain guaranteed by the timer contract.
// User      After approval, use self-synchronized reads to reduce adjacent ISB requirements. This
//           feature does not allow arbitrary access to physical counters and does not automatically
//           guarantee cross-CPU read continuity.
Ecv => CapabilityDef { id: "features.ecv", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ECV"), user: Implementation::constant("ECV") },

// HWCAP2_AFP
// Hardware  ID_AA64MMFR1_EL1.AFP is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Kernel    Validate AFP, initialize FPCR.AH/NEP/FIZ and save/recover with FPSIMD context.
//           Explicitly set task creation mode, without inheriting floating-point behavior from
//           other tasks.
// User      Use alternative floating-point semantics only in declared FPCR modes. The math library
//           and compiler must assume consistent behavior with respect to non-normal numbers/NaN.
Afp => CapabilityDef { id: "features.afp", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_AFP"), user: Implementation::constant("FPSIMD_AFP") },

// HWCAP2_RPRES
// Hardware  ID_AA64ISAR2_EL1.RPRES is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Use reciprocal and reciprocal square root estimates with enhanced precision guarantees.
//           Design subsequent iterations according to this precision, and do not treat estimate
//           instructions as exact division.
Rpres => CapabilityDef { id: "features.rpres", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_RPRES"), user: Implementation::constant("FPSIMD_RPRES") },

// HWCAP2_MTE3
// Hardware  ID_AA64PFR1_EL1.MTE is 0b0011.
// Compiler  If static data tagging/compiler instrumentation is chosen, the linking layout and
//           runtime library must jointly support it. Pure manual tagging has no dedicated fix.
// Kernel    Validate MTE3 in MTE state and mapping management, support asymmetric check modes such
//           as read-synchronized and write-asynchronous, and correctly assign asynchronous fault
//           ownership. Specify when asynchronous errors are delivered and when memory can be
//           reclaimed. Supporting this capability does not automatically select asymmetric checking
//           for a task.
// User      Select check mode via the library/kernel interface. Existing +mte does not prove MTE3
//           availability, nor does it automatically select asymmetric checking. It is not valid to
//           treat an unreported asynchronous notification as a successful access with no error.
Mte3 => CapabilityDef { id: "features.mte3", status: Status::Unimplemented,
 requires: &[Capability::Mte], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE3"), user: Implementation::constant("MTE3") },

// HWCAP2_SME
// Hardware  ID_AA64PFR1_EL1.SME shall be 0b0001 or 0b0010. Must also verify firmware's access
//           authorization for EL1/EL0 and supported vector length. The ID field alone is
//           insufficient to run user code.
// Compiler  rustc reports +sme as unstable. Leave it out of the build flags.
// Kernel    Check SME, streaming VL, and firmware authorization, configure CPACR_EL1.SMEN,
//           SMCR_EL1, and TPIDR2 access. Manage SVCR.SM/ZA, streaming Z/P, ZA, TPIDR2_EL0, and
//           floating-point state. The core team must provide sme-svl-bits. After configuring
//           SMCR_EL1, verify per-core that the actual SVL matches the configured value. The ZA
//           register data occupies (SVL / 8)² bytes, including streaming Z/P, control status, and
//           applicable FFR/ZT0. Path switching does not allocate. Streaming FFR processed according
//           to FA64 capability. Non-streaming SVE optional, support not implied herein.
// User      Perform vector/ZA matrix operations in streaming mode, explicitly manage mode
//           transitions and ZA lifecycle. Adhere to mode and shared/private ZA ABI before invoking
//           non-streaming functions.
Sme => CapabilityDef { id: "features.sme", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[Parameter::SmeSvlBits], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME"), user: Implementation::constant("FPSIMD_SME") },

// HWCAP2_SME_I16I64
// Hardware  ID_AA64SMFR0_EL1.I16I64 shall be 0b1111.
// Compiler  rustc reports +sme-i16i64 as unstable. Leave it out of the build flags.
// User      Update ZA with outer-product instructions using INT16 input and INT64 accumulation,
//           correctly selecting signed/unsigned forms and tile slicing.
SmeI16i64 => CapabilityDef { id: "features.sme_i16i64", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_I16I64"), user: Implementation::constant("FPSIMD_SME_I16I64") },

// HWCAP2_SME_F64F64
// Hardware  ID_AA64SMFR0_EL1.F64F64 must be 0b0001.
// Compiler  rustc reports +sme-f64f64 as unstable. Leave it out of the build flags.
// User      Evaluate rounding error using FP64 inputs and FP64 accumulation in outer-product
//           instructions, adhering to ZA's double-precision layout.
SmeF64f64 => CapabilityDef { id: "features.sme_f64f64", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F64F64"), user: Implementation::constant("FPSIMD_SME_F64F64") },

// HWCAP2_SME_I8I32
// Hardware  ID_AA64SMFR0_EL1.I8I32 shall be 0b1111.
// Compiler  rustc reports +sme as unstable. Leave it out of the build flags. The SME/SME2 global
//           switch covers multiple operations. Prior to future integration, all hardware
//           sub-capability constraints must be fully addressed, and the global switch cannot be
//           enabled based on this alone.
// User      Use INT8 input, INT32 accumulation outer-product instructions. Specify sign extension,
//           saturation/overflow rules, and ZA tile layout.
SmeI8i32 => CapabilityDef { id: "features.sme_i8i32", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_I8I32"), user: Implementation::constant("FPSIMD_SME_I8I32") },

// HWCAP2_SME_F16F32
// Hardware  ID_AA64SMFR0_EL1.F16F32 is 0b0001.
// Compiler  rustc reports +sme as unstable. Leave it out of the build flags. The SME/SME2 global
//           switch covers multiple operations. Prior to future integration, all hardware
//           sub-capability constraints must be fully addressed, and the global switch cannot be
//           enabled based on this alone.
// User      Outer product operation with FP16 inputs and FP32 accumulation. Mixed-precision results
//           cannot be replaced with full FP16 computation.
SmeF16f32 => CapabilityDef { id: "features.sme_f16f32", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F16F32"), user: Implementation::constant("FPSIMD_SME_F16F32") },

// HWCAP2_SME_B16F32
// Hardware  ID_AA64SMFR0_EL1.B16F32 is 0b0001.
// Compiler  rustc reports +sme as unstable. Leave it out of the build flags. The SME/SME2 global
//           switch covers multiple operations. Prior to future integration, all hardware
//           sub-capability constraints must be fully addressed, and the global switch cannot be
//           enabled based on this alone.
// User      Bilinear outer product with BF16 inputs and FP32 accumulation. Differs from FP16 in
//           data format and rounding.
SmeB16f32 => CapabilityDef { id: "features.sme_b16f32", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_B16F32"), user: Implementation::constant("FPSIMD_SME_B16F32") },

// HWCAP2_SME_F32F32
// Hardware  ID_AA64SMFR0_EL1.F32F32 is 0b0001.
// Compiler  rustc reports +sme as unstable. Leave it out of the build flags. The SME/SME2 global
//           switch covers multiple operations. Prior to future integration, all hardware
//           sub-capability constraints must be fully addressed, and the global switch cannot be
//           enabled based on this alone.
// User      Use FP32 input and accumulate outer-product instructions to update ZA. Process in
//           stream-wise VL chunks and handle tail predicate.
SmeF32f32 => CapabilityDef { id: "features.sme_f32f32", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F32F32"), user: Implementation::constant("FPSIMD_SME_F32F32") },

// HWCAP2_SME_FA64
// Hardware  ID_AA64SMFR0_EL1.FA64 is 0b0001.
// Compiler  rustc reports +sme-fa64 as unstable. Leave it out of the build flags.
// Kernel    On SME foundation, verify FA64 and configure SMCR_EL1.FA64. Complete initialization and
//           save/restore of FFR in streaming mode. Review access controls for instructions
//           explicitly allowed.
// User      Execute additional A64 instructions in streaming mode only when FA64 is available.
//           Usage of streaming SVE FFR and cross-mode calls still adhere to state conventions.
SmeFa64 => CapabilityDef { id: "features.sme_fa64", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_FA64"), user: Implementation::constant("FPSIMD_SME_FA64") },

// HWCAP2_WFXT
// Hardware  ID_AA64ISAR2_EL1.WFXT is 0b0010.
// Compiler  rustc reports +wfxt as unstable. Leave it out of the build flags.
// Kernel    Verify WFxT against firmware trap policy and respectively configure authorization for
//           WFET/WFIT. The scheduler must not equate exit from waiting instruction with receipt of
//           an interrupt or fulfillment of a wait condition.
// User      Set absolute timeout based on counter timer baseline, wait, then recheck condition.
//           Execution permission for user WFIT is independent of WFET. This item does not depend on
//           or generate EVTSTRM.
Wfxt => CapabilityDef { id: "features.wfxt", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("WFXT"), user: Implementation::constant("WFXT") },

// HWCAP2_EBF16
// Hardware  ID_AA64ISAR1_EL1.BF16 is 0b0010. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// User      Use existing BF16 operations with enhanced BF16 semantics. Precision and rounding
//           guarantees come from hardware sub-capability and cannot be inferred solely from the
//           compiler permitting BF16 instructions.
Ebf16 => CapabilityDef { id: "features.ebf16", status: Status::Unimplemented,
 requires: &[Capability::Bf16], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_EBF16"), user: Implementation::constant("FPSIMD_EBF16") },

// HWCAP2_SVE_EBF16
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.BF16 is 0b0010.
// User      Enhances BF16 precision and rounding semantics for SVE operations. Enabling only the
//           basic BF16 instruction set does not guarantee enhanced behavior.
SveEbf16 => CapabilityDef { id: "features.sve_ebf16", status: Status::Unimplemented,
 requires: &[Capability::Svebf16], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_EBF16"), user: Implementation::constant("FPSIMD_SVE_EBF16") },

// HWCAP2_CSSC
// Hardware  ID_AA64ISAR2_EL1.CSSC must be 0b0001 or 0b0010.
// Compiler  rustc reports +cssc as unstable. Leave it out of the build flags.
// Kernel    Verify basic CSSC instruction support. No additional task state required, the compiler
//           may select these instructions during ordinary integer operations, detection must occur
//           early.
// User      Use newly added integer minimum, maximum, and bit count instructions. Do not infer
//           availability of subsequent CMPBR instructions.
Cssc => CapabilityDef { id: "features.cssc", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CSSC"), user: Implementation::constant("CSSC") },

// HWCAP2_RPRFM
// Hardware  ID_AA64ISAR2_EL1.RPRFM is 0b0001.
// Kernel    Validate RPRFM support, constrain valid address range and prefetch parameters. Do not
//           establish additional register context.
// User      Issue range prefetch hints based on data span and access patterns. Do not rely on
//           prefetch completeness or use it to verify address accessibility. Performance gains must
//           be measured under actual workloads.
Rprfm => CapabilityDef { id: "features.rprfm", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RPRFM"), user: Implementation::constant("RPRFM") },

// HWCAP2_SVE2P1
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.SVEver is 0b0010 or 0b0011.
// Compiler  rustc reports +sve2p1 as unstable. Leave it out of the build flags.
// User      Use the new predicate and vectorized operations from SVE 2.1. Function signature,
//           predicate state, and VL constraints conform to the corresponding ABI.
Sve2p1 => CapabilityDef { id: "features.sve2p1", status: Status::Unimplemented,
 requires: &[Capability::Sve2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE2P1"), user: Implementation::constant("FPSIMD_SVE2P1") },

// HWCAP2_SME2
// Hardware  ID_AA64SMFR0_EL1.SMEver must be 0b0001/0b0010/0b0011.
// Compiler  rustc reports +sme2 as unstable. Leave it out of the build flags.
// Kernel    Independently verify SMEver in SME state management, manage access to ZT0, and add
//           initialization, saving, and restoration of 512-bit ZT0. Ensure that switching,
//           exceptions, and cross-task reuse do not leak its contents.
// User      Use SME2-enabled multi-vector and matrix operations, manage ZT0 lookup state and ZA
//           lifecycle via ABI. SME baseline support does not replace SME2 validation.
Sme2 => CapabilityDef { id: "features.sme2", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME2"), user: Implementation::constant("FPSIMD_SME2") },

// HWCAP2_SME2P1
// Hardware  ID_AA64SMFR0_EL1.SMEver must be 0b0010 or 0b0011.
// Compiler  rustc reports +sme2p1 as unstable. Leave it out of the build flags.
// Kernel    Operations involving ZT0 depend on SME2 for save and restore.
// User      Use the new instructions of SME 2.1, adhering to streaming mode, vector grouping, and
//           ZA/ZT0 calling conventions. Optional data types remain independently selectable.
Sme2p1 => CapabilityDef { id: "features.sme2p1", status: Status::Unimplemented,
 requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME2P1"), user: Implementation::constant("FPSIMD_SME2P1") },

// HWCAP2_SME_I16I32
// Hardware  After verifying the base SME, check each core: if ID_AA64SMFR0_EL1.I16I32 is 0b0101,
//           proceed. Otherwise, conform to specifications.
// Compiler  rustc reports +sme2 as unstable. Leave it out of the build flags. The SME/SME2 global
//           switch covers multiple operations. Prior to future integration, all hardware
//           sub-capability constraints must be fully addressed, and the global switch cannot be
//           enabled based on this alone.
// Kernel    Operations involving ZT0 depend on SME2 for save and restore.
// User      Use INT16 input, INT32 accumulation operations, and verify group, signality, and
//           accumulation width per instruction core.
SmeI16i32 => CapabilityDef { id: "features.sme_i16i32", status: Status::Unimplemented,
 requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_I16I32"), user: Implementation::constant("FPSIMD_SME_I16I32") },

// HWCAP2_SME_BI32I32
// Hardware  After verifying the base SME, check each core: if ID_AA64SMFR0_EL1.BI32I32 is 0b0001.
// Compiler  rustc reports +sme2 as unstable. Leave it out of the build flags. The SME/SME2 global
//           switch covers multiple operations. Prior to future integration, all hardware
//           sub-capability constraints must be fully addressed, and the global switch cannot be
//           enabled based on this alone.
// Kernel    Operations involving ZT0 depend on SME2 for save and restore.
// User      Use binary integer matrix operations to encode bit matrices according to instruction
//           rules, group them, and interpret INT32 accumulation results.
SmeBi32i32 => CapabilityDef { id: "features.sme_bi32i32", status: Status::Unimplemented,
 requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_BI32I32"), user: Implementation::constant("FPSIMD_SME_BI32I32") },

// HWCAP2_SME_B16B16
// Hardware  After verifying the base SME, check each core: if ID_AA64SMFR0_EL1.B16B16 is 0b0001.
//           All other fields must conform to specifications.
// Compiler  rustc reports +sme-b16b16 as unstable. Leave it out of the build flags.
// User      Non-broadened operations with BF16 inputs and BF16 outputs. Explicitly specify
//           intermediate precision, without relying on the error assumptions from BF16 to FP32.
SmeB16b16 => CapabilityDef { id: "features.sme_b16b16", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_B16B16"), user: Implementation::constant("FPSIMD_SME_B16B16") },

// HWCAP2_SME_F16F16
// Hardware  After verifying the base SME, check each core: if ID_AA64SMFR0_EL1.F16F16 is 0b0001.
//           All other fields must conform to specifications.
// Compiler  rustc reports +sme-f16f16 as unstable. Leave it out of the build flags.
// User      Check for overflow, rounding, and ZA/vector element layout in non-widened operations
//           with FP16 input and FP16 output.
SmeF16f16 => CapabilityDef { id: "features.sme_f16f16", status: Status::Unimplemented,
 requires: &[Capability::Sme], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F16F16"), user: Implementation::constant("FPSIMD_SME_F16F16") },

// HWCAP2_MOPS
// Hardware  ID_AA64ISAR2_EL1.MOPS is 0b0001.
// Compiler  rustc reports +mops as unstable. Leave it out of the build flags.
// Kernel    Validate MOPS, configure SCTLR_EL1.MSCEn for access control. Implement MOPS exceptions
//           and sequence restart, maintain modified address/length registers, and handle page
//           faults, preemption, and migration.
// User      Use matched prologue/main/epilogue copy or fill sequences, respecting operand
//           constraints. Library memcpy/memset replacements must support exception-post-restart
//           semantics.
Mops => CapabilityDef { id: "features.mops", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MOPS"), user: Implementation::constant("MOPS") },

// HWCAP2_HBC
// Hardware  ID_AA64ISAR2_EL1.BC is 0b0001.
// Compiler  rustc reports +hbc as unstable. Leave it out of the build flags.
// Kernel    Verify HBC. BC.cond uses regular context, and the kernel does not require additional
//           state area.
// User      Use consistent branch hints where branch behavior is specified. Hints do not alter the
//           logical outcome of conditional branches, and benefits must be empirically verified.
Hbc => CapabilityDef { id: "features.hbc", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("HBC"), user: Implementation::constant("HBC") },

// HWCAP2_SVE_B16B16
// Hardware  ID_AA64PFR0_EL1.SVE is 0b0001 and ID_AA64ZFR0_EL1.B16B16 is 0b0001/0b0010.
// Compiler  rustc reports +sve-b16b16 as unstable. Leave it out of the build flags.
// User      Use BF16 operations without widening to FP32, and evaluate rounding, overflow, and
//           error based on BF16 intermediate results.
SveB16b16 => CapabilityDef { id: "features.sve_b16b16", status: Status::Unimplemented,
 requires: &[Capability::Sve], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SVE_B16B16"), user: Implementation::constant("FPSIMD_SVE_B16B16") },

// HWCAP2_LRCPC3
// Hardware  ID_AA64ISAR1_EL1.LRCPC is 0b0011.
// Compiler  rustc reports +rcpc3 as unstable. Leave it out of the build flags.
// Kernel    Verify LRCPC3 level. Individually review alignment, atomicity, and memory ordering for
//           newly added paired and vector accesses. Specific vector forms additionally depend on
//           FPSIMD authorization.
// User      Use the newly added RCpc load/store instructions. Vector register access requires
//           selection of ASIMD and its associated context.
Lrcpc3 => CapabilityDef { id: "features.lrcpc3", status: Status::Unimplemented,
 requires: &[Capability::Ilrcpc], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LRCPC3"), user: Implementation::constant("LRCPC3") },

// HWCAP2_LSE128
// Hardware  ID_AA64ISAR0_EL1.Atomic is 0b0011.
// Compiler  rustc reports +lse128 as unstable. Leave it out of the build flags.
// Kernel    Verify the Atomic field corresponds to LSE128 level. Review newly added 128-bit atomic
//           operations, memory types, and 16-byte alignment outside of CASP. No new task registers
//           added.
// User      Verify atomicity and memory ordering via explicit 128-bit atomic interfaces or assembly
//           with new operations. Compiler support for this does not equate to Rust automatically
//           providing all 128-bit atomic APIs.
Lse128 => CapabilityDef { id: "features.lse128", status: Status::Unimplemented,
 requires: &[Capability::Atomics], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LSE128"), user: Implementation::constant("LSE128") },

// HWCAP2_FPMR
// Hardware  Per-core verification of ID_AA64PFR2_EL1.FPMR=0b0001 to ensure authorized access to
//           relevant registers. Do not conflate the existence of registers with full FP8
//           format/operation support.
// Kernel    After verifying FPMR, establish valid initial values and extend the task's
//           floating-point context save/restore for FPMR. It falls outside the original FPCR/FPSR
//           save scope, and the FP8 operation pre-mode must be determined.
// User      Set convention mode when using instructions controlled by FPMR. Adhere to register
//           preservation convention at call boundaries. Support for FPMR does not imply the
//           presence of any FP8 operation or format.
Fpmr => CapabilityDef { id: "features.fpmr", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FPMR"), user: Implementation::constant("FPSIMD_FPMR") },

// HWCAP2_LUT
// Hardware  ID_AA64ISAR2_EL1.LUT is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +lut as unstable. Leave it out of the build flags.
// User      Using vector lookup instructions like LUTI, organize tables and indices as specified by
//           the instruction. It is not a direct substitute for arbitrary-sized memory lookup
//           tables.
Lut => CapabilityDef { id: "features.lut", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_LUT"), user: Implementation::constant("FPSIMD_LUT") },

// HWCAP2_FAMINMAX
// Hardware  ID_AA64ISAR3_EL1.FAMINMAX is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state
//           on task switches.
// Compiler  rustc reports +faminmax as unstable. Leave it out of the build flags.
// User      Use floating-point min/max operations comparing by absolute value to verify NaN,
//           positive/negative zero, and selection semantics when absolute values are equal.
Faminmax => CapabilityDef { id: "features.faminmax", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_FAMINMAX"), user: Implementation::constant("FPSIMD_FAMINMAX") },

// HWCAP2_F8CVT
// Hardware  ID_AA64FPFR0_EL1.F8CVT is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +fp8 as unstable. Leave it out of the build flags. The fp8 covers a set
//           of format/convert capability. When future access is made, the full capability set must
//           be verified, and passage of the switch cannot be permitted based solely on this
//           hardware check.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Convert between FP8 and wider floating-point formats, verifying the selected FP8
//           format, scaling, rounding, saturation, and NaN encoding. The operations and format
//           entries must be selected. The kernel must preserve FPMR, and ordinary kernel code does
//           not enable FP8 instruction generation.
F8cvt => CapabilityDef { id: "features.f8cvt", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8CVT"), user: Implementation::constant("FPSIMD_F8CVT") },

// HWCAP2_F8FMA
// Hardware  ID_AA64FPFR0_EL1.F8FMA is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +fp8fma as unstable. Leave it out of the build flags.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Verify actual accumulation format, FPMR scaling, and rounding mode for FP8 input
//           multiply-accumulate instructions. The operations and format entries must be selected.
//           The kernel must preserve FPMR, and ordinary kernel code does not enable FP8 instruction
//           generation.
F8fma => CapabilityDef { id: "features.f8fma", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8FMA"), user: Implementation::constant("FPSIMD_F8FMA") },

// HWCAP2_F8DP4
// Hardware  ID_AA64FPFR0_EL1.F8DP4 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +fp8dot4 as unstable. Leave it out of the build flags.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Use FP8 four-way dot product, arrange four-way inputs according to instruction layout,
//           and verify accumulation format. The operations and format entries must be selected. The
//           kernel must preserve FPMR, and ordinary kernel code does not enable FP8 instruction
//           generation.
F8dp4 => CapabilityDef { id: "features.f8dp4", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8DP4"), user: Implementation::constant("FPSIMD_F8DP4") },

// HWCAP2_F8DP2
// Hardware  ID_AA64FPFR0_EL1.F8DP2 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +fp8dot2 as unstable. Leave it out of the build flags.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Use FP8 two-way dot product, arrange two-way inputs according to instruction layout,
//           and verify accumulation format. The operations and format entries must be selected. The
//           kernel must preserve FPMR, and ordinary kernel code does not enable FP8 instruction
//           generation.
F8dp2 => CapabilityDef { id: "features.f8dp2", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8DP2"), user: Implementation::constant("FPSIMD_F8DP2") },

// HWCAP2_F8E4M3
// Hardware  ID_AA64FPFR0_EL1.F8E4M3 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +fp8 as unstable. Leave it out of the build flags. The fp8 covers a set
//           of format/convert capability. When future access is made, the full capability set must
//           be verified, and passage of the switch cannot be permitted based solely on this
//           hardware check.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Encode and interpret FP8 data in E4M3 format. This specification only commits to the
//           format, and any conversion, dot-product, or matrix operations must be implemented
//           separately. The operations and format entries must be selected. The kernel must
//           preserve FPMR, and ordinary kernel code does not enable FP8 instruction generation.
F8e4m3 => CapabilityDef { id: "features.f8e4m3", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8E4M3"), user: Implementation::constant("FPSIMD_F8E4M3") },

// HWCAP2_F8E5M2
// Hardware  ID_AA64FPFR0_EL1.F8E5M2 is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  rustc reports +fp8 as unstable. Leave it out of the build flags. The fp8 covers a set
//           of format/convert capability. When future access is made, the full capability set must
//           be verified, and passage of the switch cannot be permitted based solely on this
//           hardware check.
// Kernel    Independent validation of this FP8 sub-capability. Relies on FPSIMD and FPMR for
//           initialization and task switch preservation. The format bit and operation bit are
//           separately verified. Neither can be inferred from the other.
// User      Encode and interpret FP8 data in E5M2 format. Differs from E4M3 in dynamic range and
//           special values, requiring separate operation instructions. The operations and format
//           entries must be selected. The kernel must preserve FPMR, and ordinary kernel code does
//           not enable FP8 instruction generation.
F8e5m2 => CapabilityDef { id: "features.f8e5m2", status: Status::Unimplemented,
 requires: &[Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_F8E5M2"), user: Implementation::constant("FPSIMD_F8E5M2") },

// HWCAP2_SME_LUTV2
// Hardware  ID_AA64SMFR0_EL1.LUTv2 is 0b0001.
// Compiler  rustc reports +sme-lutv2 as unstable. Leave it out of the build flags.
// Kernel    Operations involving ZT0 depend on SME2 for save and restore.
// User      Use SME lookup table extension and initialize ZT0/related table states per instruction,
//           respecting index and element layout constraints.
SmeLutv2 => CapabilityDef { id: "features.sme_lutv2", status: Status::Unimplemented,
 requires: &[Capability::Sme2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_LUTV2"), user: Implementation::constant("FPSIMD_SME_LUTV2") },

// HWCAP2_SME_F8F16
// Hardware  ID_AA64SMFR0_EL1.F8F16 is 0b0001.
// Compiler  rustc reports +sme-f8f16 as unstable. Leave it out of the build flags.
// Kernel    Save and restore FPMR and check the input FP8 format.
// User      Use FP8 input (supported formats) for outer product with FP16 accumulation, preset
//           FPMR, and verify ZA layout and accumulation error.
SmeF8f16 => CapabilityDef { id: "features.sme_f8f16", status: Status::Unimplemented,
 requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F8F16"), user: Implementation::constant("FPSIMD_SME_F8F16") },

// HWCAP2_SME_F8F32
// Hardware  ID_AA64SMFR0_EL1.F8F32 is 0b0001.
// Compiler  rustc reports +sme-f8f32 as unstable. Leave it out of the build flags.
// Kernel    Save and restore FPMR and check the input FP8 format.
// User      Use FP8 input for outer product with FP32 accumulation, preset FPMR, and verify ZA
//           layout and accumulation error.
SmeF8f32 => CapabilityDef { id: "features.sme_f8f32", status: Status::Unimplemented,
 requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_F8F32"), user: Implementation::constant("FPSIMD_SME_F8F32") },

// HWCAP2_SME_SF8FMA
// Hardware  ID_AA64SMFR0_EL1.SF8FMA is 0b0001.
// Compiler  rustc reports +ssve-fp8fma as unstable. Leave it out of the build flags.
// Kernel    Save and restore FPMR and check the input FP8 format.
// User      In streaming vector mode, use FP8 multiply-accumulate. Verify input format and FPMR
//           mode. Ordinary non-streaming FP8 cannot support inference of this operation.
SmeSf8fma => CapabilityDef { id: "features.sme_sf8fma", status: Status::Unimplemented,
 requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SF8FMA"), user: Implementation::constant("FPSIMD_SME_SF8FMA") },

// HWCAP2_SME_SF8DP4
// Hardware  ID_AA64SMFR0_EL1.SF8DP4 is 0b0001.
// Compiler  rustc reports +ssve-fp8dot4 as unstable. Leave it out of the build flags.
// Kernel    Save and restore FPMR and check the input FP8 format.
// User      Use FP8 four-way dot product in streaming vector mode, properly organize four-way
//           inputs and accumulation results, and preconfigure FPMR.
SmeSf8dp4 => CapabilityDef { id: "features.sme_sf8dp4", status: Status::Unimplemented,
 requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SF8DP4"), user: Implementation::constant("FPSIMD_SME_SF8DP4") },

// HWCAP2_SME_SF8DP2
// Hardware  ID_AA64SMFR0_EL1.SF8DP2 is 0b0001.
// Compiler  rustc reports +ssve-fp8dot2 as unstable. Leave it out of the build flags.
// Kernel    Save and restore FPMR and check the input FP8 format.
// User      Use FP8 two-way dot product in streaming vector mode, properly organize two-way inputs
//           and accumulation results, and preconfigure FPMR.
SmeSf8dp2 => CapabilityDef { id: "features.sme_sf8dp2", status: Status::Unimplemented,
 requires: &[Capability::Sme, Capability::Fpmr], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_SME_SF8DP2"), user: Implementation::constant("FPSIMD_SME_SF8DP2") },

// HWCAP2_POE
// Hardware  ID_AA64MMFR3_EL1.S1POE is 0b0001. All other encodings must be confirmed according to
//           specifications.
// Kernel    Check Stage-1 POE and access authorization, initialize TCR2_EL1/CPACR_EL1 control and
//           permission indices, maintain POR_EL0 and similar cover state with task isolation. Cover
//           permissions and base page table permissions must be interpreted jointly.
// User      Adjust the granted access scope via privilege override of the runtime library, adhering
//           to POR_EL0 update and call boundary conventions. Privilege override cannot acquire
//           permissions not granted in the base mapping.
Poe => CapabilityDef { id: "features.poe", status: Status::Unimplemented,
 requires: &[Capability::Tcr2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("POE"), user: Implementation::constant("POE") },

// HWCAP3_MTE_FAR
// Hardware  ID_AA64PFR2_EL1.MTEFAR is 0b0001. All other encodings must be confirmed according to
//           specifications.
// Compiler  If static data tagging/compiler instrumentation is chosen, the linking layout and
//           runtime library must jointly support it. Pure manual tagging has no dedicated fix.
// Kernel    On MTE error handling, validate MTEFAR. Report fault address based on exception type
//           and FAR validity rules. Avoid using address fields still declared invalid by the
//           architecture.
// User      The fault handling interface can use effective addresses to locate errors, but it
//           cannot reliably determine that all asynchronous tag errors provide precise addresses.
MteFar => CapabilityDef { id: "features.mte_far", status: Status::Unimplemented,
 requires: &[Capability::Mte], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE_FAR"), user: Implementation::constant("MTE_FAR") },

// HWCAP3_MTE_STORE_ONLY
// Hardware  ID_AA64PFR2_EL1.MTESTOREONLY is 0b0001.
// Compiler  If static data tagging/compiler instrumentation is chosen, the linking layout and
//           runtime library must jointly support it. Pure manual tagging has no dedicated fix.
// Kernel    Validate MTESTOREONLY and implement write-only check task control and exception
//           handling. Switch back to recovery mode, and do not mistakenly claim that read
//           operations are protected by tag.
// User      Run library/kernel interface to select mode that checks only write accesses. Read
//           overflow may still not trigger tag errors, and diagnostics should be designed according
//           to this guarantee.
MteStoreOnly => CapabilityDef { id: "features.mte_store_only", status: Status::Unimplemented,
 requires: &[Capability::Mte], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MTE_STORE_ONLY"), user: Implementation::constant("MTE_STORE_ONLY") },

// HWCAP3_LSFE
// Hardware  ID_AA64ISAR3_EL1.LSFE is 0b0001. Enable FP/ASIMD access and preserve FPSIMD state on
//           task switches.
// Compiler  LLVM calls this +lsfe. Check rustc support before passing it as a flag.
// User      Implement shared floating-point data updates via floating-point atomic operation
//           interfaces, explicitly specifying access width, alignment, memory ordering, and
//           floating-point rounding semantics. Ordinary f32/f64 reads and writes are not atomic
//           operations.
Lsfe => CapabilityDef { id: "features.lsfe", status: Status::Unimplemented,
 requires: &[Capability::Fp], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("FPSIMD_LSFE"), user: Implementation::constant("FPSIMD_LSFE") },

// HWCAP3_LS64
// Hardware  ID_AA64ISAR1_EL1.LS64 shall be 0b0001/0b0010/0b0011/0b0100. Must also satisfy
//           interconnect, device address, and alignment contracts.
// Compiler  LLVM calls this +ls64. Check rustc support before passing it as a flag.
// Kernel    Verify the interconnect and 64-byte atomic transaction support for each device memory
//           region. Configure relevant EL0 access permissions, restrict user mapping ranges, and
//           handle unsupported accesses.
// User      Execute LD64B/ST64B only on device addresses explicitly supported and properly aligned.
//           HWCAP3_LS64 indicates CPU capability only and cannot be used to prove that any memory
//           can support 64-byte atomic access.
Ls64 => CapabilityDef { id: "features.ls64", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LS64"), user: Implementation::constant("LS64") },

// Hardware  Check the implementation level, available counter count, and firmware access
//           permissions of ID_AA64PFR0_EL1.AMU. Verify counter semantics during low-power states
//           and address errata such as Cortex-A510 2457168.
// Compiler  LLVM calls this +am. Check rustc support before passing it as a flag. The kernel checks
//           and enables this feature. User code needs no extra flags.
// Kernel    Initialize and authorize AMU counters by usage, establish per-CPU sampling, overflow,
//           and low-power handling. Constant-rate counters affected by errata cannot be used as
//           reliable measurement basis.
// User      Obtain data via the kernel's monitoring interface. If direct counter reading is
//           permitted, explicit authorization and migration semantics are still required, and
//           counter values must not be treated as a global, unified timestamp.
Amu => CapabilityDef { id: "features.amu", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("AMU"), user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR2_EL1.TTL and verify the current page granularity against the page
//           table hierarchy. The presence of TLBI instructions does not imply TTL hints are
//           available.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Encode the correct TTL hint for TLBI only when the translation level is known.
//           Otherwise use a valid form without level hints, covering all page granularities and
//           levels.
// User      Applications require no instruction switches or initialization. Page table invalidation
//           and cross-core synchronization are handled by the kernel.
Ttl => CapabilityDef { id: "features.ttl", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TTL"), user: Implementation::NONE },

// Hardware  Check each CPU's CTR_EL0.DIC and model errata. DIC=1 indicates that explicit I-cache
//           invalidate can be omitted during certain instruction consistency flows, but not all
//           cache maintenance operations can be omitted.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Adjust the generated code and executable mapping cache maintenance sequences to
//           preserve required barriers and cross-core synchronization. Continue to work around
//           errata such as Neoverse-N1 1542419.
// User      Follow the kernel's code synchronization interface conventions when generating or
//           modifying executable code. Arbitrary device cache maintenance must not be omitted.
CacheDic => CapabilityDef { id: "features.cache_dic", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CACHE_DIC"), user: Implementation::NONE },

// Hardware  Check CTR_EL0.IDC. If a valid IDC is derived from CLIDR_EL1, it must satisfy the
//           architecture-defined LoC/LoUU/LoUIS conditions, and all relevant CPUs must be verified.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    In the data-to-instruction coherence flow, skip unnecessary clean to PoU for valid IDC,
//           while retaining DSB/ISB and required I-cache operations. DMA coherence is handled
//           separately.
// User      The code generator complies with the kernel-provided cache synchronization interface.
//           This optimization does not authorize applications to skip DMA clean.
CacheIdc => CapabilityDef { id: "features.cache_idc", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("CACHE_IDC"), user: Implementation::NONE },

// Hardware  CnP enables cores within the same shareability domain to share address translation
//           cache when using common translation table entries.
// Compiler  No extra flags or configuration constants required.
// Kernel    Each ARM core maintains its own kernel page table, user page table, and ASID. Address
//           translation across cores does not require sharing. Use CnP=0 when writing to TTBR0_EL1
//           and TTBR1_EL1.
// User      No user configuration required.
Cnp => CapabilityDef { id: "features.cnp", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR2_EL1.E0PD to verify the layout of user and kernel address spaces in
//           TTBR0/TTBR1.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Configure TCR_EL1.E0PD0/E0PD1 to restrict EL0 translation for specified address ranges.
//           Verify exception semantics and entry mapping, and do not equate this directly with full
//           KPTI mitigation.
// User      Users can only access mappings permitted by the kernel and do not require additional
//           instruction parameters.
E0pd => CapabilityDef { id: "features.e0pd", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("E0PD"), user: Implementation::NONE },

// Hardware  Check if ID_AA64MMFR1_EL1.PAN reaches PAN3/EPAN level. The presence of base PAN does
//           not guarantee the existence of enhanced execution permission constraints.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Enhance control and auditing of user memory temporary accesses, exception entry, and
//           recovery sequences on the base PAN mechanism. The +pan option does not replace the
//           initialization of EPAN control bits.
// User      The application does not need to explicitly set PAN. When the kernel accesses user
//           mappings, enhanced permission checks must be enforced.
Epan => CapabilityDef { id: "features.epan", status: Status::Unimplemented,
 requires: &[Capability::Pan], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("EPAN"), user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR1_EL1.PAN on every core for baseline PAN support.
// Compiler  +pan allows the kernel to use the PAN instruction, protected by the kernel when enabled
//           at boot time.
// Kernel    At startup, set PSTATE.PAN=1 and SCTLR_EL1.SPAN=0. The exception entry point is
//           hardware-set PAN. Rebuild protection upon CPU power-down recovery. The kernel reads and
//           writes user frames via its own RAM linear mapping.
// User      Normal user programs do not manipulate PAN and do not need this compiler flag.
//           Legitimate system calls are handled by the kernel.
Pan => CapabilityDef { id: "features.pan", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  Verify ID_AA64PFR0_EL1.GIC, the actual GICD and GICR implementations, and firmware
//           authorization for the system register CPU interface.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Configure ICC_SRE_EL1 and ICC_* interfaces to establish priority, EOI, SGI,
//           Redistributor, and cross-core routing, and apply corresponding GIC/SoC errata.
// User      Access devices via kernel interrupts or driver interfaces. Ordinary user space does not
//           directly access ICC_* privileged registers.
Gicv3 => CapabilityDef { id: "features.gicv3", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GICV3"), user: Implementation::NONE },

// Hardware  Verify ID_AA64PFR2_EL1.GCIE, platform connectivity, and firmware authorization, and
//           detect the actual GICv5 controller.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Implement the configuration, routing, synchronization, and interrupt completion
//           protocols for GICv5, and verify them against actual hardware. Do not simply replace the
//           GICv3 model detection.
// User      Applications operate via the kernel interrupt interface with no corresponding
//           user-level instruction switch.
Gicv5 => CapabilityDef { id: "features.gicv5", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("GICV5"), user: Implementation::NONE },

// Hardware  The GICv3 CPU interface sets the interrupt priority threshold for this core via
//           ICC_PMR_EL1.
// Compiler  No extra flags or configuration constants required.
// Kernel    Moana uses the same priority for IRQs it manages. During kernel execution, IRQs are
//           masked via DAIF.I. Long operations check for pending interrupts at explicit preemption
//           points. The kernel disallows interrupt nesting, so no dynamic adjustment of PMR is
//           required. The existing GICv3 path sets the PMR during startup and saves and restores
//           the register during power state transitions.
// User      No user configuration required.
GicPrioMasking => CapabilityDef { id: "features.gic_prio_masking", status: Status::Implemented,
 requires: &[Capability::Gicv3], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  When ICC_CTLR_EL1.PMHE = 0, the GIC does not use PMR as an interrupt distribution hint.
//           Relaxing PMR threshold does not require a separate DSB SY for this write.
// Compiler  No extra flags or configuration constants required.
// Kernel    Moana masks IRQs via DAIF.I, and PMR is written only during GICv3 initialization and
//           power recovery. The current path does not have a dedicated DSB SY for PMR writes. The
//           barrier required by the redistributor is still executed.
// User      No user configuration required.
GicRelaxedSync => CapabilityDef { id: "features.gic_relaxed_sync", status: Status::Implemented,
 requires: &[Capability::GicPrioMasking], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  Check the physical address width and the ID_AA64MMFR0_EL1 field for the selected
//           granule (TGran4 for 4 KiB or TGran16 for 16 KiB).
// Kernel    Configure TCR_EL1.DS and the translation controls. Adjust stage 1 descriptor address
//           bits, shareability fields, page table levels and TLBI operands for LPA2.
// User      No compiler flag is needed. Pointers and syscall addresses must fit the chosen layout.
Lpa2 => CapabilityDef { id: "features.lpa2", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LPA2"), user: Implementation::NONE },

// Hardware  Check the 64 KiB granularity of ID_AA64MMFR2_EL1.VARange's 52-bit capability; 4 KiB or
//           16 KiB granularity must be combined with LPA2 and the corresponding TGran field, and
//           cannot rely uniformly on a single path.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Fixed VA bit width and page granularity, adjusted page table hierarchy, standardized
//           address validation, address masking, and kernel/user boundaries. Address layout
//           parameters are defined by target configuration.
// User      The runtime, allocator, and serialization code for address spaces must support actual
//           VA ranges. It is not assumed that all high 16 bits are always available for tagging.
Va52 => CapabilityDef { id: "features.va52", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[Parameter::VaBits, Parameter::PageSize, Parameter::TranslationMode], parameters_pending: false, kernel: Implementation::constant("VA52"), user: Implementation::NONE },

// Hardware  Per-core validation of ID_AA64ISAR1_EL1.LS64 to meet LS64_V level (0b0010), or
//           including it in LS64_ACCDATA=0b0011 or LS64WB=0b0100, followed by interconnect, target
//           device, and access permission verification.
// Compiler  LLVM calls this +ls64. Check rustc support before passing it as a flag.
// Kernel    Check the LS64_V sublevel, and verify device protocol and state return semantics.
//           Configure ST64BV access permissions, cannot simply allow all device addresses based on
//           basic LS64.
// User      Use ST64BV to read transaction status at device addresses the platform declares
//           compatible. Handle failures according to the protocol and bound retries. No HWCAP flag
//           can replace the capability contract for each device address.
Ls64V => CapabilityDef { id: "features.ls64_v", status: Status::Unimplemented,
 requires: &[Capability::Ls64], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("LS64_V"), user: Implementation::constant("LS64_V") },

// Hardware  Check ID_AA64MMFR2_EL1.BBM and combine with CPU implementation guarantees. The two
//           conditions are that break-before-make can be relaxed and TLB conflict aborts do not
//           occur.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Relax BBM only for descriptor changes explicitly allowed by hardware, still performing
//           required TLB invalidation, barriers, and concurrent page table synchronization.
// User      The application does not modify the page table, so this instruction or cfg is
//           unnecessary. One cannot assume that arbitrary mapping changes incur no synchronization
//           overhead.
Bbml2Noabort => CapabilityDef { id: "features.bbml2_noabort", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("BBML2_NOABORT"), user: Implementation::NONE },

// Hardware  Check ID_AA64DFR0_EL1.PMUVer, actual counter count and width, firmware access
//           restrictions, and overflow interrupt connections.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Configure events, counters, and overflow interrupts. Clearly define ownership,
//           migration, and access policies based on CPU or task, to prevent state contamination
//           among different tasks.
// User      Authorize PMU control per-thread or per-core, then enable/disable and read via PMU
//           context. Direct access to PMU registers from EL0 is disabled.
Pmuv3 => CapabilityDef { id: "features.pmuv3", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR3_EL1.S1PIE and TCR2 support, verify page table format and permission
//           index combinations.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Initialize PIR_EL1 and PIRE0_EL1, configure TCR2_EL1, and encode the permission
//           indices. Rewrite permission composition and checks. The old AP, PXN, and UXN semantics
//           no longer apply.
// User      The application uses standard memory permission interfaces, with the kernel mapping
//           permission requests to a selected page table format.
S1pie => CapabilityDef { id: "features.s1pie", status: Status::Unimplemented,
 requires: &[Capability::Tcr2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("S1PIE"), user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR3_EL1.SCTLRX. The presence of the register does not imply that each
//           feature bit is implemented.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Establish a valid initial value for SCTLR2_EL1, set control bits according to the
//           selected sub-function and complete synchronization. Do not inherit unknown bit values
//           left by firmware.
// User      Users cannot directly configure SCTLR2_EL1. There is no corresponding user compilation
//           parameter.
Sctlr2 => CapabilityDef { id: "features.sctlr2", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("SCTLR2"), user: Implementation::NONE },

// Hardware  When selected, the kernel boots and performs per-core verification of
//           ID_AA64PFR0_EL1.RAS.
// Compiler  The kernel uses +ras. User space does not need to add compilation flags for this
//           feature.
// Kernel    Base CPU support reuses the existing SError policy. In EL0, if the structured SError
//           reports a correctable error (CE) or an uncorrected error (UEO) that has not been
//           consumed, the original thread may be returned. All other EL0 SError and all EL1 SError
//           are trapped on this core. Synchronous exceptions use existing dispatching. Platform
//           error logging ownership, ECC isolation, and recovery are defined by the specific board
//           type.
// User      This is handled by the kernel.
Ras => CapabilityDef { id: "features.ras", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  Check the V1P1 level of ID_AA64PFR0_EL1.RAS, or the base RAS level plus the 1.1
//           extension from ID_AA64PFR1_EL1.RAS_frac. Do not consider only the base RAS bit.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Explain the record and state semantics of version 1.1 RAS processing, verify clear,
//           error attribution, and recovery flows; + RAS alone is insufficient to prove these
//           hardware semantics.
// User      The application does not require a separate compilation flag. Error handling relies on
//           the kernel's RAS strategy.
Rasv1p1 => CapabilityDef { id: "features.rasv1p1", status: Status::Unimplemented,
 requires: &[Capability::Ras], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("RASV1P1"), user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR3_EL1.TCRX. Prior to using each subfeature within the register,
//           independently verify its corresponding capability bit.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Initialize TCR2_EL1 before using features such as S1PIE, S1POE, HAFT. The valid bit
//           values and configuration order for TCR are determined by the selected subfeatures.
// User      Users do not directly configure translation control registers. No instruction switch is
//           provided for this feature.
Tcr2 => CapabilityDef { id: "features.tcr2", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TCR2"), user: Implementation::NONE },

// Hardware  Check ID_AA64MMFR1_EL1.TIDCP1 and firmware entry routing. Access to
//           implementation-defined features is governed by architecture specifications.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Configure SCTLR_EL1.TIDCP and similar control bits to handle exceptions generated by
//           EL0 implementation-defined instructions and register accesses, specifying an explicit
//           allow list and rejection policies.
// User      Users cannot assume that implementation-defined access can always be performed. Denied
//           accesses are handled according to the kernel exception policy.
Tidcp1 => CapabilityDef { id: "features.tidcp1", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TIDCP1"), user: Implementation::NONE },

// Hardware  Check the RANGE level of ID_AA64ISAR0_EL1.TLB and verify page granularity and the TLBI
//           format used.
// Compiler  The kernel enables extensions via assembly instructions locally, without requiring
//           global target features to be added for the image.
// Kernel    At 4 KiB granularity, use local RVAE1 when removing a 2 MiB or 1 GiB user page table
//           subtree. Larger subtrees use local ASID invalidation.
// User      The application triggers a fault via the kernel-mapped interface and has no authority
//           to directly execute TLBI.
TlbRange => CapabilityDef { id: "features.tlb_range", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("TLB_RANGE"), user: Implementation::NONE },

// Hardware  Check the HAFT level in ID_AA64MMFR1_EL1.HAFDBS, and the TCR2 and base hardware access
//           bits support.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Configure TCR2_EL1.HAFT to manage access bits of table descriptors. During concurrent
//           page table modifications, hardware updates cannot be overridden, and clear/fail
//           operations adhere to ordering requirements.
// User      Users do not manipulate page table access bits. The kernel can use them to tune access
//           statistics and page recycling policies.
Haft => CapabilityDef { id: "features.haft", status: Status::Unimplemented,
 requires: &[Capability::HwAf, Capability::Tcr2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("HAFT"), user: Implementation::NONE },

// Hardware  Hardware DBM can track the first write to a page mapping by updating the page table
//           permission bit record.
// Compiler  No extra flags or configuration constants required.
// Kernel    Moana sets the AP bit in the page table directly according to the capability permission
//           when establishing a mapping. The current page table strategy does not require dirty
//           page tracking, using TCR_EL1.HD=0 and DBM=0.
// User      Users still access memory under the mapping permissions.
HwDbm => CapabilityDef { id: "features.hw_dbm", status: Status::Implemented,
 requires: &[Capability::HwAf], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Hardware  Read per-core CTR_EL0, CLIDR_EL1, and required CCSIDR_EL1 information to validate cache
//           line, index, and aliasing conditions. The byte size of IminLine/DminLine is 4 << field
//           value. The common scan step length must not exceed the effective maintenance
//           granularity of any related CPU. Software anti-tamper sharing and non-coherent DMA
//           alignment must be determined separately according to cache/interconnect paths.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags.
// Kernel    Use a two-step stride parameter to scan the I/D cache range, handling the first and
//           last row segments and aliases. Cannot simply take the maximum row width from
//           heterogeneous CPUs. IDC/DIC optimization and cache errata reuse corresponding
//           features/errata entries. DMA alignment is separately specified by actual device via
//           dma-cache-alignment-bytes. Smaller step sizes increase maintenance frequency. The step
//           size is validated at initialization, and subsequent maintenance uses the validated
//           value.
// User      The runtime and user space drivers must adhere to a consistent cache maintenance and
//           alignment convention, and cannot infer hardware cache line sizes from compiler
//           defaults.
CacheGeometry => CapabilityDef { id: "features.cache_geometry", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[Parameter::IcacheLineBytes, Parameter::DcacheLineBytes, Parameter::IcachePipt, Parameter::IcacheMaintenanceStepBytes, Parameter::DcacheMaintenanceStepBytes], parameters_pending: false, kernel: Implementation::constant("CACHE_GEOMETRY"), user: Implementation::NONE },

// Hardware  Verify ID_AA64PFR0_EL1.MPAM/related version field, memory system MSC, resource
//           monitoring capability, and firmware ownership. CPU support does not imply MSC
//           availability.
// Compiler  LLVM calls this +mpam. Check rustc support before passing it as a flag. The kernel
//           checks and enables this feature. User code needs no extra flags.
// Kernel    Initialize the CPU's PARTID/PMG and MSC partitions/monitoring policies, maintain
//           identity during task switching. Partition granularity and shared resource contention
//           must be evaluated based on hardware.
// User      Through the kernel-provided resource allocation interface, strategy is requested.
//           Ordinary user programs do not directly write MPAM privileged registers.
Mpam => CapabilityDef { id: "features.mpam", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("MPAM"), user: Implementation::NONE },

// Hardware  This is the page table isolation strategy, and there is no direct CPU feature bit
//           indicating "support for KPTI". It verifies address space layout, ASID budget, and the
//           required CPU behaviors to mitigate.
// Compiler  The kernel checks and enables this feature. User code needs no extra flags. Section
//           layout, addresses, and retention rules for the entry trampoline.
// Kernel    Establish entry trampoline, kernel/user page table switching, ASID pairing, and TLB
//           synchronization rules to ensure interrupt and exception entry points are reachable
//           prior to context switch. Measure additional latency for system calls and interrupts.
// User      The application does not require compiler flags and can still map or access kernel
//           addresses without relying on a user space runtime.
Kpti => CapabilityDef { id: "features.kpti", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("KPTI"), user: Implementation::NONE },

// Hardware  Hardware AF updates can set the AF bit of a page table entry to 1 when accessing the
//           mapping.
// Compiler  No extra flags or configuration constants required.
// Kernel    Moana preconfigures AF=1 when establishing leaf mappings. The current page table
//           strategy does not need to track access status and uses TCR_EL1.HA=0.
// User      No user configuration required.
HwAf => CapabilityDef { id: "features.hw_af", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  AmpereOne / AmpereOne A. AC03_CPU_38, AC04_CPU_10. Linux matches all revisions.
// Kernel    On CPU initialization, explicitly clear TCR_EL1.HA/HD to disable inheritance of
//           firmware-left hardware A/D update states. Page table access flags and dirty bits are
//           maintained in software. The cost of additional page faults and write protection
//           handling is accounted for in the memory management path.
ErratumAmpereErratumAc03Cpu38 => CapabilityDef { id: "errata.ampere_erratum_ac03_cpu_38", status: Status::Unimplemented,
 requires: &[], conflicts: &[Capability::HwAf, Capability::HwDbm], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_AMPERE_AC03_CPU_38"), user: Implementation::NONE },

// Affected  Cortex-A53 r0p0–r0p2, with L2, AMBA 4 ACE/AXI master interfaces.
// Kernel    Replace affected D-cache clean with clean+invalidate, covering DMA handoff and
//           executable code cache maintenance entry points. Retain corresponding barrier and dirty
//           data ownership rules. For EL0 executable clean operations, use controlled trap and
//           recovery to avoid bypassing kernel sequences. Additional failures increase cache refill
//           and maintenance latency, with cost scaling with the size of the maintenance region.
// User      User cache maintenance is handled via kernel-provided bypass interfaces. Direct DC
//           clean execution relies on kernel exception handling. No global target-feature required.
//           User libraries cannot arbitrarily drop existing ordering requirements.
Erratum826319 => CapabilityDef { id: "errata.826319", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_826319"), user: Implementation::NONE },

// Affected  Cortex-A53 r0p0–r0p2, with L2, AMBA 5 CHI master interface.
// Kernel    Replace affected D-cache clean with clean+invalidate, covering DMA handoff and
//           executable code cache maintenance entry points. Retain corresponding barrier and dirty
//           data ownership rules. For EL0 executable clean operations, use controlled trap and
//           recovery to avoid bypassing kernel sequences. Additional failures increase cache refill
//           and maintenance latency, with cost scaling with the size of the maintenance region.
// User      User cache maintenance is handled via kernel-provided bypass interfaces. Direct DC
//           clean execution relies on kernel exception handling. No global target-feature required.
//           User libraries cannot arbitrarily drop existing ordering requirements.
Erratum827319 => CapabilityDef { id: "errata.827319", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_827319"), user: Implementation::NONE },

// Affected  Cortex-A53 r0p0–r0p2, coherent interconnect.
// Kernel    Replace affected D-cache clean with clean+invalidate, covering DMA handoff and
//           executable code cache maintenance entry points. Retain corresponding barrier and dirty
//           data ownership rules. For EL0 executable clean operations, use controlled trap and
//           recovery to avoid bypassing kernel sequences. Additional failures increase cache refill
//           and maintenance latency, with cost scaling with the size of the maintenance region.
// User      User cache maintenance is handled via kernel-provided bypass interfaces. Direct DC
//           clean execution relies on kernel exception handling. No global target-feature required.
//           User libraries cannot arbitrarily drop existing ordering requirements.
Erratum824069 => CapabilityDef { id: "errata.824069", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_824069"), user: Implementation::NONE },

// Affected  Cortex-A53 r0p0–r0p1, with L2, coherent interconnect.
// Kernel    Replace affected D-cache clean with clean+invalidate, covering DMA handoff and
//           executable code cache maintenance entry points. Retain corresponding barrier and dirty
//           data ownership rules. For EL0 executable clean operations, use controlled trap and
//           recovery to avoid bypassing kernel sequences. Additional failures increase cache refill
//           and maintenance latency, with cost scaling with the size of the maintenance region.
// User      User cache maintenance is handled via kernel-provided bypass interfaces. Direct DC
//           clean execution relies on kernel exception handling. No global target-feature required.
//           User libraries cannot arbitrarily drop existing ordering requirements.
Erratum819472 => CapabilityDef { id: "errata.819472", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_819472"), user: Implementation::NONE },

// Affected  Cortex-A57 r0p0–r1p2.
// Compiler  The target-cpu or generic instruction expansion switch does not automatically fix all
//           MMIO reads. Manual modification of access wrappers and hand-written assembly is
//           required.
// Kernel    Centralize Device MMIO read operations into a bypassed acquire-load sequence, covering
//           all access widths and inline assembly. Retain barriers required by device protocols.
//           Stronger access ordering increases MMIO latency.
// User      When user-space drivers directly read Device MMIO, they use the same acquire-load
//           sequence to avoid races. A regular volatile load is not sufficient. Ordinary
//           applications that do not access MMIO require no additional actions.
Erratum832075 => CapabilityDef { id: "errata.832075", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_832075"), user: Implementation::constant("ERRATUM_832075") },

// Affected  Cortex-A53 r0p0–r0p4. R0p4 with REVIDR bit8 indicating exception fixer. Brahma-B53
//           r0p0.
// Compiler  The build script passes through linker_fixes to uniformly inject
//           --fix-cortex-a53-843419 into the final ELF. The aarch64-unknown-none target in the
//           fixed toolchain includes this flag. LLD treats repeated enablements of the same flag as
//           a single enable.
// Kernel    Kernel ELF application linking bypass for affected core groups, loader applies errata
//           from executed core group's errata set. Fixes the jump target layout based on the final
//           instruction layout, with the jump landing at the executable output section containing
//           the original instruction.
// User      Each user ELF applies fixes during final linking. External pre-linked ELFs must be
//           handled by their build flow to avoid conflicts.
Erratum843419 => CapabilityDef { id: "errata.843419", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation { linker_fixes: &["cortex-a53-843419"], ..Implementation::NONE }, user: Implementation { linker_fixes: &["cortex-a53-843419"], ..Implementation::NONE } },

// Affected  All revisions of Cortex-A55. Linux also matches Kryo4xx Silver rdpe (corresponding to
//           A55 r1p0).
// Kernel    Disable TCR_EL1.HD and related hardware DBM update paths, not inheriting firmware
//           settings. Page table dirty bits, write protection, and COW are handled in software. May
//           increase write miss page fault and handling latency. Hardware AF and hardware dirty
//           update are separately evaluated. AF is not automatically disabled.
Erratum1024718 => CapabilityDef { id: "errata.1024718", status: Status::Unimplemented,
 requires: &[], conflicts: &[Capability::HwDbm], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1024718"), user: Implementation::NONE },

// Affected  Linux 7.0 matches Cortex-A55 r0p0 to r2p0. TF-A for RK3588 also explicitly enables
//           workarounds for this errata.
// Kernel    Verify firmware and kernel's responsibility for translation paths separately.
//           Construction is permitted only if both the boot firmware and the actual exception level
//           avoidance contracts are validated.
Erratum1530923 => CapabilityDef { id: "errata.1530923", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  Cortex-A55, Linux matches all revisions.
// Kernel    Execute specified repeated TLBI and DSB in the affected failure sequence. Defer
//           avoidance to the TLB maintenance interface. Verify individually the applicability
//           sequences for local, broadcast, range invalidation, unmap, and permission changes. Do
//           not modify only a single unmap call. Repetitive invalidation and completion barriers
//           increase page table update and cross-core TLB synchronization latency.
Erratum2441007 => CapabilityDef { id: "errata.2441007", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2441007"), user: Implementation::NONE },

// Affected  Cortex-A76 r0p0–r3p0. Kryo4xx Gold rcpe–rfpe correspond to these revisions.
// Kernel    Execute specified repeated TLBI and DSB in the affected failure sequence. Defer
//           avoidance to the TLB maintenance interface. Verify individually the applicability
//           sequences for local, broadcast, range invalidation, unmap, and permission changes. Do
//           not modify only a single unmap call. Repetitive invalidation and completion barriers
//           increase page table update and cross-core TLB synchronization latency.
Erratum1286807 => CapabilityDef { id: "errata.1286807", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1286807"), user: Implementation::NONE },

// Affected  Cortex-A76 r0p0–r3p1. Kryo4xx Gold rcpe–rfpf. Linux enables this workarounds only when
//           is_kernel_in_hyp_mode() is true. Applicability in pure EL1 remains to be confirmed by
//           vendor errata documentation.
// Kernel    First verify that Moana runs purely in EL1 and single-stepping debugging satisfies the
//           trigger condition, then define the corresponding avoidance cfg. The reference
//           implementation recovers interrupt identification through SVC-path assisted single-step
//           exception recovery and saves/restores debug state. It cannot be directly loaded into
//           EL1. This statement cannot be used as evidence that the CPU debug path is supported
//           until compatibility and complete sequence validation is confirmed.
Erratum1463225 => CapabilityDef { id: "errata.1463225", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  Neoverse-N1. Linux matches all revisions and requires CTR_EL0.DIC=1, with firmware
//           support.
// Kernel    Without relying on CTR_EL0.DIC, omitting cross-core code modifications and achieving
//           unified, complete code synchronization interface for cache maintenance. Control the
//           path allowing users to directly read CTR and its visible DIC value, preventing users
//           from omitting maintenance based on raw values. Verify firmware patch fixes. The
//           additional cache maintenance increases the cost of code loading, modification, and
//           cross-core synchronization.
// User      The user code loader, runtime, and hand-written cache maintenance code must not depend
//           on DIC to bypass. Perform necessary maintenance via system code synchronization
//           interface. Modifying only the kernel flush implementation is insufficient to override
//           user-provided maintenance sequences.
Erratum1542419 => CapabilityDef { id: "errata.1542419", status: Status::Unimplemented,
 requires: &[], conflicts: &[Capability::CacheDic], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1542419"), user: Implementation::constant("ERRATUM_1542419") },

// Affected  Cortex-A77 r0p0–r1p0: firmware patch required.
// Kernel    Execute DMB SY before and after each read of PAR_EL1, centrally encapsulate and audit
//           all direct register reads. Firmware patch must be verified concurrently. Merely adding
//           an EL1 barrier does not constitute a complete fix. Additional full-system barriers
//           increase address translation latency.
Erratum1508412 => CapabilityDef { id: "errata.1508412", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_1508412"), user: Implementation::NONE },

// Affected  Cortex-A510 r0p0–r0p2.
// Kernel    Disable TCR_EL1.HD and related hardware DBM update paths, not inheriting firmware
//           settings. Page table dirty bits, write protection, and COW are handled in software. May
//           increase write miss page fault and handling latency. Hardware AF and hardware dirty
//           update are separately evaluated. AF is not automatically disabled.
Erratum2051678 => CapabilityDef { id: "errata.2051678", status: Status::Unimplemented,
 requires: &[], conflicts: &[Capability::HwDbm], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2051678"), user: Implementation::NONE },

// Affected  Cortex-A510 r0p0–r1p1. R1p1 with REVIDR bit25 indicating fixer exception. The issue
//           involves BFMMLA with shared NEON resources. The shared mode cannot be reliably
//           determined using a generic ID register, thus conservatively disabling BF16.
// Compiler  bf16 is a required constraint, not an optional optimization. Builds are rejected when
//           conflicting with +bf16 or implicit BF16-enabled target-cpu/extensions. Must also verify
//           dependency on enhanced capability for BF16/SVE BF16. Cannot rely on parameter order to
//           silently resolve conflicts.
// Kernel    Do not use faulty BF16 instructions. Do not advertise BF16/SVE BF16 availability to
//           users. Constraints include controlled vector assembly, independently compiled code, and
//           precompiled libraries. The standard softfloat kernel must not be re-introduced for BF16
//           in any other configuration. Use a computation path independent of BF16. Clearing HWCAP
//           alone does not prevent users from executing instructions.
// User      All user code targets are prohibited from using affected BF16 instructions, including
//           intrinsics, function-level extensions, and hand-written assembly. Global -bf16 limits
//           only compiler-generated code and does not repair existing machine code or prevent
//           arbitrary assembly. Precompiled inputs must be validated separately.
Erratum2658417 => CapabilityDef { id: "errata.2658417", status: Status::Unimplemented,
 requires: &[], conflicts: &[Capability::Bf16, Capability::Svebf16], parameters: &[], parameters_pending: false, kernel: Implementation { constant: Some("ERRATUM_2658417"), target_features: &["-bf16"], ..Implementation::NONE }, user: Implementation { constant: Some("ERRATUM_2658417"), target_features: &["-bf16"], ..Implementation::NONE } },

// Affected  Fixes introduced from Cortex-A510 r0p0 to r1p1, with r1p2 onwards.
// Kernel    Execute specified repeated TLBI and DSB in the affected failure sequence. Defer
//           avoidance to the TLB maintenance interface. Verify individually the applicability
//           sequences for local, broadcast, range invalidation, unmap, and permission changes. Do
//           not modify only a single unmap call. Repetitive invalidation and completion barriers
//           increase page table update and cross-core TLB synchronization latency.
Erratum2441009 => CapabilityDef { id: "errata.2441009", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2441009"), user: Implementation::NONE },

// Affected  Cortex-A510 r0p0–r1p1.
// Kernel    Do not use the affected AMU constant-speed counters for frequency estimation or
//           scheduling capacity, as the relevant interfaces are reported as unavailable. If user
//           AMU access is enabled, the usage of that counter must be constrained. Other counters
//           are individually assessed and not collectively deemed corrupted.
// User      User monitoring tools must not rely on this fixed counter for frequency calculation.
//           They should use the kernel-provided effective timing/statistics interfaces.
Erratum2457168 => CapabilityDef { id: "errata.2457168", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2457168"), user: Implementation::NONE },

// Affected  Cortex-A715, Linux matches all revisions.
// Kernel    Enforce strict break-before-make permission changes and required TLBI/barriers for
//           affected users. Paths related to mapping creation, permission switching, page/block
//           translation, etc., cannot be addressed by merely modifying the standard mprotect entry.
//           Additional failures and synchronization increase mapping update overhead, and
//           transiently invalid page table states must be accounted for in concurrent access
//           design.
Erratum2645198 => CapabilityDef { id: "errata.2645198", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2645198"), user: Implementation::NONE },

// Affected  Cortex-A520 r0p0–r0p1.
// Kernel    Execute TLBI and sync barrier during the specified EL0 return sequence, covering system
//           call, interrupt, and exception returns. Avoid concentrating at a common return entry
//           point to prevent omissions or redundant maintenance. Each return incurs additional
//           latency and subsequent TLB refill overhead.
Erratum2966298 => CapabilityDef { id: "errata.2966298", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_2966298"), user: Implementation::NONE },

// Affected  Cortex-A510, Linux matches all revisions.
// Kernel    Execute TLBI and sync barrier during the specified EL0 return sequence, covering system
//           call, interrupt, and exception returns. Avoid concentrating at a common return entry
//           point to prevent omissions or redundant maintenance. Each return incurs additional
//           latency and subsequent TLB refill overhead.
Erratum3117295 => CapabilityDef { id: "errata.3117295", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_3117295"), user: Implementation::NONE },

// Affected  The following CPUs cover all revisions in the reference matching. The numbers after the
//           model are errata numbers for similar issues on the corresponding product: Cortex-A76
//           3324349, A77 3324348, A78 3324344, A78C 3324346/3324347. A710 3324338, A715 3456084,
//           A720 3456091, A725 3456106. Cortex-X1 3324344, X1C 3324346, X2 3324338, X3 3324335, X4
//           3194386, X925 3324334. Neoverse-N1 3324349, N2 3324339, N3 3456111, V1 3324341, V2
//           3324336, V3/V3AE 3312417. Microsoft Azure Cobalt 100 3324339. The reference matching
//           also includes Cortex-A720AE, whose individual number has not yet been confirmed.
// Kernel    Modify SSBS requires context synchronization. The baseline approach uses ISB to avoid
//           the need for SB instruction support. Verify context switch, exception return, and
//           mitigation setting interfaces. Do not promise to users that setting MSR SSBS alone
//           reliably achieves state change. When users directly manipulate SSBS, they must also
//           satisfy user-side sequence constraints. The hidden capability advertise itself does not
//           prohibit the original instruction.
// User      User direct modification of SSBS controlled implementation must follow MSR with ISB.
//           Library functions and inline assembly must be audited. The kernel performs the required
//           synchronization when setting policy through its interfaces. A global target-feature
//           setting alone cannot supply the necessary barriers.
Erratum3194386 => CapabilityDef { id: "errata.3194386", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_3194386"), user: Implementation::constant("ERRATUM_3194386") },

// Affected  Arm SI L1 system interconnect and non-coherent DMA proxy. Not determined solely by CPU
//           MIDR.
// Kernel    Before handing over to a non-coherent DMA proxy, perform the required second round of
//           CMO on the respective region and complete the barrier. Unify the DMA ownership transfer
//           interface. Maintenance overhead scales with region size and must be accounted for
//           within device transfer preparation and completion latency budgets.
Erratum4311569 => CapabilityDef { id: "errata.4311569", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_4311569"), user: Implementation::NONE },

// Affected  ThunderX ITS. Based on ITS IIDR and platform verification, involves two identifiers:
//           22375 and 24313.
// Kernel    Respectively implement #22375's DeviceID/device table 20-bit/8 MiB constraint and
//           #24313's BASER nCnB attribute. Cannot simply reduce table size while continuing to use
//           hardware-reported cache attributes. Table memory is pre-planned to avoid temporary
//           allocations in interrupt paths.
ErratumCaviumErratum22375 => CapabilityDef { id: "errata.cavium_erratum_22375", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_22375"), user: Implementation::NONE },

// Affected  ThunderX multi-node ITS. IO source, collection/CPU on different nodes.
// Kernel    Enforce platform-specific multi-node topology constraints for ITS/LPI routing,
//           collection/CPU binding, and table allocation to prevent erroneous cross-node SYNC.
//           Avoidance must be implemented during route configuration. It should not be replaced by
//           infinite waiting or retransmitting SYNC. It may limit interrupt affinity selection.
ErratumCaviumErratum23144 => CapabilityDef { id: "errata.cavium_erratum_23144", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_23144"), user: Implementation::NONE },

// Affected  ThunderX #23154 and #38545 related to GICv3 CPU-interface issues. Reference CPU
//           matching covers all revisions: THUNDERX, THUNDERX_81XX, THUNDERX_83XX, OCTX2_98XX,
//           OCTX2_96XX, OCTX2_95XX, OCTX2_95XXN, OCTX2_95XXMM, OCTX2_95XXO. This is a set of models
//           for combination avoidance. The model number corresponding to each type must be
//           confirmed separately according to the chip documentation.
// Kernel    Add required synchronization in the ICC_IAR1_EL1 acknowledgment sequence, and handle
//           spurious interrupts that occur after deactivation but are re-asserted. Determine
//           applicability of two avoidance mechanisms by model. Additionally synchronize and filter
//           entry costs into interrupt handling.
ErratumCaviumErratum23154 => CapabilityDef { id: "errata.cavium_erratum_23154", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_23154"), user: Implementation::NONE },

// Affected  ThunderX T88 pass1.x–2.1 (MIDR r0p0–r1p1). T81 pass1.0 (r0p0).
// Kernel    On the context switch path during address space transition, perform I-cache
//           invalidations and barriers to override cache state for non-current ASID. It is not
//           sufficient to arbitrarily perform a maintenance update after a regular TLBI call. A
//           context switch additionally incurs instruction cache invalidation and refill overhead.
ErratumCaviumErratum27456 => CapabilityDef { id: "errata.cavium_erratum_27456", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_27456"), user: Implementation::NONE },

// Affected  ThunderX2 / Broadcom Vulcan family: Linux supports all revisions. Under SMT, may affect
//           another hardware thread in the same core.
// Kernel    Load/store/PRFM operations are disallowed between TTBR writing to the corresponding ISB
//           and placement within a controlled assembly block. Cover all TTBR switch and
//           initialization entry points to prevent the compiler from inserting stack accesses or
//           prefetches between two separate assembly blocks.
ErratumCaviumTx2Erratum219 => CapabilityDef { id: "errata.cavium_tx2_erratum_219", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_TX2_219"), user: Implementation::NONE },

// Affected  Partial implementation of Fujitsu A64FX for versions 1.0/1.1. When corresponding TTBR
//           translates using TCR.NFD0/NFD1.
// Kernel    Keep NFD0/NFD1 cleared during initialization and subsequent TCR updates, without
//           inheriting firmware-residual values. Other page table and address translation control
//           bits remain configured according to their respective constraints.
ErratumFujitsuErratum010001 => CapabilityDef { id: "errata.fujitsu_erratum_010001", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_FUJITSU_010001"), user: Implementation::NONE },

// Affected  Falkor v1 r0p0 and Kryo family matching. When TTBRx_EL1's ASID changes together with
//           BADDR.
// Kernel    Audit the path where both TTBR's ASID and BADDR change, and exclude erroneous
//           walk-cache translation by leveraging Moana's address space layout. Reference KPTI
//           trampoline: write TTBR with execute-after-write, issue ISB. Perform TLBI VAE1 on the 2
//           MiB region covering the vector. Then execute DSB NSH. The address and range cannot be
//           directly ported. Measure the switching cost of additional TLB maintenance after
//           implementing its own sequence.
ErratumQcomFalkorErratum1003 => CapabilityDef { id: "errata.qcom_falkor_erratum_1003", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_FALKOR_1003"), user: Implementation::NONE },

// Affected  Falkor v1 r0p0 and Kryo family matching. When executing TLBI xxIS followed by DSB.
// Kernel    Execute specified repeated TLBI and DSB in the affected failure sequence. Defer
//           avoidance to the TLB maintenance interface. Verify individually the applicability
//           sequences for local, broadcast, range invalidation, unmap, and permission changes. Do
//           not modify only a single unmap call. Repetitive invalidation and completion barriers
//           increase page table update and cross-core TLB synchronization latency.
ErratumQcomFalkorErratum1009 => CapabilityDef { id: "errata.qcom_falkor_erratum_1009", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_FALKOR_1009"), user: Implementation::NONE },

// Affected  Qualcomm QDF2400 ITS, identity verification by SoC/ITS.
// Kernel    Fix the actual ITT entry size to 16 bytes, and all table allocations, indexing, and
//           alignment are calculated based on this. No dependency on the original TYPER's 8-byte
//           report. Table memory budget is reserved based on actual size.
ErratumQcomQdf2400Erratum0065 => CapabilityDef { id: "errata.qcom_qdf2400_erratum_0065", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_QDF2400_0065"), user: Implementation::NONE },

// Affected  Falkor v1/v2. SCTLR_ELn.M bit transition from 1 to 0 for MMU-off.
// Kernel    Insert an ISB before the specified transition sequence where SCTLR.M clears from 1 to
//           0. Cover reset, low-power, and other MMU-off entry points. Cannot replace with an ISB
//           after writing SCTLR.
ErratumQcomFalkorErratumE1041 => CapabilityDef { id: "errata.qcom_falkor_erratum_e1041", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_QCOM_FALKOR_E1041"), user: Implementation::NONE },

// Affected  NVIDIA Carmel, Linux matches all revisions.
// Kernel    All TTBR initialization and update paths retain CnP=0, and general CnP is not enabled
//           due to ID declaration support. Cannot inherit firmware settings. May lose benefits from
//           shared translation structures.
ErratumNvidiaCarmelCnpErratum => CapabilityDef { id: "errata.nvidia_carmel_cnp_erratum", status: Status::Unimplemented,
 requires: &[], conflicts: &[Capability::Cnp], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_NVIDIA_CARMEL_CNP"), user: Implementation::NONE },

// Affected  GIC600 integration on Rockchip RK3566/RK3568. Determination should not be based solely
//           on Cortex CPU model.
// Kernel    The tables and data accessed by GIC/ITS must be allocated below 4 GiB, subject to
//           32-bit DMA address and low-address allocation constraints. Reserve required regions
//           during boot and verify reachability. This constraint does not limit CPU usage of
//           high-address memory.
ErratumRockchipErratum3568002 => CapabilityDef { id: "errata.rockchip_erratum_3568002", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ROCKCHIP_3568002"), user: Implementation::NONE },

// Affected  Integration of GIC600 on Rockchip RK3588.
// Kernel    Use non-shareable attributes for relevant ITS/redistributor tables and perform explicit
//           cache maintenance required for device visibility after updates. Determine DMA coherency
//           by device path. Maintenance cost is borne by table updates and interrupt routing
//           configuration paths.
ErratumRockchipErratum3588001 => CapabilityDef { id: "errata.rockchip_erratum_3588001", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ROCKCHIP_3588001"), user: Implementation::NONE },

// Affected  The affected cores listed in Arm announcement 112137 include Cortex-A76. Even if only
//           one core type is affected, the entire platform must comply with mitigation
//           requirements. TF-A has enabled EL3 mitigation for RK3588.
// Kernel    After selecting this option, the actual boot firmware and kernel must still be verified
//           against the evasion covenant.
ErratumCve202510263 => CapabilityDef { id: "errata.cve_2025_10263", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  NXP LS2080A/LS1043A. Linux uses timer node fsl with erratum-a008585 attribute to
//           identify. Specific revisions must be confirmed by platform documentation.
// Kernel    Counter read in a continuous manner until two consecutive reads yield equal values.
//           Shared clock reading and deadline computation use avoidance mechanism. Determine retry
//           upper bound based on platform clock conditions, report failure upon exhaustion. Retry
//           execution increases execution time jitter.
// User      The time interface for moana_std and similar components that directly reads the CNTVCT
//           uses the same filtering and bounded failure rules. It can also be uniformly obtained
//           via the kernel time service, but the uncorrected direct read paths must be disabled.
//           Third-party runtimes are similarly constrained.
ErratumFslErratumA008585 => CapabilityDef { id: "errata.fsl_erratum_a008585", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_FSL_A008585"), user: Implementation::constant("ERRATUM_FSL_A008585") },

// Affected  HiP05/06/07. Linux detects HiSilicon timer, erratum-161010101 or corresponding ACPI OEM
//           information.
// Kernel    Read consecutively and filter valid counts where the unsigned difference between
//           adjacent reads is less than 32. Kernel timing and timer programming share the same
//           implementation. Determine the retry upper bound based on platform conditions, and
//           report failure if exhaustion occurs and the read value remains unstable.
// User      The user-time interface for direct reading of CNTVCT uses the same filtering, retry
//           upper bound, and failure rules. When using the kernel time service, do not read
//           directly. Cannot fix only the kernel while retaining an uncorrected user fast path.
ErratumHisiliconErratum161010101 => CapabilityDef { id: "errata.hisilicon_erratum_161010101", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISILICON_161010101"), user: Implementation::constant("ERRATUM_HISILICON_161010101") },

// Affected  Cortex-A73, reference matching covers all revisions. Affects reads near bit32 flip of
//           CNTVCT/CNTPCT.
// Kernel    Read sequentially old and new. If ((old ^ new) >> 32) & 1 is non-zero, select old.
//           Otherwise, select new. Clock reading and deadline computation share this sequence,
//           preserving the ISB and compiler ordering required by the call site. Fixed for two
//           reads, no retry loop.
// User      The moana_std and other user libraries that directly read CNTVCT use the same dual-read
//           selection sequence and sorting constraints. The kernel time service is handled by the
//           kernel. The global target-feature does not automatically correct the original MRS.
Erratum858921 => CapabilityDef { id: "errata.858921", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_858921"), user: Implementation::constant("ERRATUM_858921") },

// Affected  Allwinner A64/R18. Linux uses allwinner,erratum-unknown1 timer property. Not all
//           Cortex-A53 cores are affected.
// Kernel    If ((value + 1) & 0x1ff) <= 1, discard the current read value and retry. The operation
//           uses wraparound semantics based on the counter width. The reference implementation
//           allows at most 150 attempts. Moana must establish a retry bound from the platform's
//           counter and CPU frequencies. Return explicit errors or enter fault handling on
//           exhaustion, without using exceptional values as time or deadline.
// User      A user-space library that directly reads counter uses the same filtering and bounded
//           failure rules. It can also read via the kernel time service. The maximum latency caused
//           by retries must be accounted for in the time interface budget. Infinite loops should
//           not be used to achieve seemingly stable readings.
ErratumSun50iErratumUnknown1 => CapabilityDef { id: "errata.sun50i_erratum_unknown1", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_SUN50I_UNKNOWN1"), user: Implementation::constant("ERRATUM_SUN50I_UNKNOWN1") },

// Affected  Arm MMU-500 issues #841119, #826419, #562869, #1047329. Specific affected versions for
//           each number must be verified by die revision. Before clearing CPRE in r2p0,
//           ACR.CACHE_LOCK must be unlocked, and Secure SACR must be unlocked.
// Kernel    Disable next-page prefetch/CPRE for each context bank during SMMU reset/init. After
//           r2p0, the ACR.CACHE_LOCK must first be unlocked and the Secure SACR must be confirmed
//           to allow modifications. After writing, a read-back validation must be performed. If the
//           validation fails, the configuration cannot be used. Disabling prefetching may reduce
//           device address translation performance, without affecting CPU target-feature.
ErratumArmSmmuMmu500CpreErrata => CapabilityDef { id: "errata.arm_smmu_mmu_500_cpre_errata", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ARM_SMMU_MMU_500_CPRE"), user: Implementation::NONE },

// Affected  Neoverse-N1 EL1 SError path. Uses a unified fatal handling mechanism, without requiring
//           separate MIDR selection.
// Kernel    In EL1 RAS SError handling, errors reported as Uncorrected Unrecoverable (UEU) enter
//           the fatal path. This classification does not justify isolating the error and resuming
//           execution. Apply the relevant RAS rules to other syndromes. Do not generalize this
//           erratum to all errors. If the unified error strategy has already halted execution for
//           both UEU and Uncontainable, directly reuse it without needing a separate errata cfg or
//           CPU-specific assignment.
ErratumN11349291 => CapabilityDef { id: "errata.n1_1349291", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  Arm MMU-600, IIDR variant=0 and revision <= 2.
// Kernel    Remove dependency on SMMU SEV completion notification. Use a reliable command
//           completion protocol instead. Polling or other waiting must have an upper bound and a
//           failure exit. Measure the cost of additional waiting, and do not replace with infinite
//           WFE/polling to avoid.
ErratumMmu6001076982 => CapabilityDef { id: "errata.mmu600_1076982", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_MMU600_1076982"), user: Implementation::NONE },

// Affected  Arm MMU-700: Reference driver does not further differentiate revisions for this product
//           ID.
// Kernel    Disable BTM, and enforce CMDQ synchronization for required command queue operations to
//           ensure the device stops using old translations. Synchronous waiting must have an upper
//           bound and failure handling. Explicitly maintain and synchronize the IOMMU mapping
//           update delay.
ErratumMmu7002812531 => CapabilityDef { id: "errata.mmu700_2812531", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_MMU700_2812531"), user: Implementation::NONE },

// Affected  GIC-700 variant 0/1/2, involving SPI/ESPI routing across CPUs. Reference IIDR match:
//           (IIDR & 0xff0e0fff) == 0x0400043b, or (IIDR & 0xff0f0fff) == 0x0402043b. Must also
//           determine whether deactivation is occurring on a non-target CPU based on interrupt
//           affinity, and this cannot be applied universally.
// Kernel    For an SPI or ESPI whose targets exclude the current CPU, deactivate the interrupt
//           through the distributor's ICACTIVER register. Order operations according to the EOI
//           mode. If EOIR also deactivates the interrupt, wait for it to complete with DSB SY
//           before writing ICACTIVER. Interrupt type and valid target CPU must still determine
//           whether to run at interrupt completion. Additional MMIO/barrier entry introduces
//           latency.
ErratumGic7002941627 => CapabilityDef { id: "errata.gic700_2941627", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_GIC700_2941627"), user: Implementation::NONE },

// Affected  ThunderX CN88xx, OcteonTX CN83xx/CN81xx, OcteonTX2 CN93xx/CN96xx/CN98xx/CNF95xx.
//           Reference GIC IIDR match: (IIDR & 0xe8f00fff) == 0xa000034c.
// Kernel    Avoid reading GICD_TYPER2 during initialization, and constrain subsequent flow based on
//           platform-known capability. It is not valid to first attempt a read and then assume that
//           the reserved bit returns zero. The probe itself may generate a synchronized External
//           Abort.
ErratumCavium38539 => CapabilityDef { id: "errata.cavium_38539", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_38539"), user: Implementation::NONE },

// Affected  Cavium CN88xx, multi-SMMU system. The number of context-banks per SMMU determines the
//           allocated address range.
// Kernel    For SMMU instances within the system, enforce non-overlapping ASID/VMID ranges. At
//           initialization, verify total capacity based on context-bank count. All context
//           allocations adhere to this partitioning. Uniqueness across a single SMMU is not
//           guaranteed.
ErratumCavium27704 => CapabilityDef { id: "errata.cavium_27704", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_CAVIUM_27704"), user: Implementation::NONE },

// Affected  ThunderX2 SMMUv3. The registration table has #74, but the near-implementation does not
//           reliably establish a one-to-one correspondence between interrupt quirk numbers and
//           shared interrupts, requiring verification with vendor documentation.
// Kernel    First, verify the trigger conditions and complete workarounds for issue #74 using
//           vendor documentation, then define the specific cfg. It is known that ThunderX2 has
//           implementation differences in shared IRQ handling. Drivers must handle all interrupt
//           sources, but cannot yet equate this handling to the fix in #74.
ErratumTx274 => CapabilityDef { id: "errata.tx2_74", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  ThunderX2 SMMUv3. The registration table has #126, the mapping between PAGE0_REGS_ONLY
//           and the number still requires verification from the manufacturer.
// Kernel    First, verify the mapping between #126 and register space constraints using vendor
//           documentation, then define the specific cfg. It is known that cn9900 has
//           PAGE0_REGS_ONLY handling, allowing access to relevant queue registers via page0 offset.
//           This does not justify claiming that #126 has complete mitigation.
ErratumTx2126 => CapabilityDef { id: "errata.tx2_126", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  MMU-500 integration on Marvell Armada-AP806.
// Kernel    Split the access to relevant 64-bit registers into two 32-bit accesses in specified
//           order, and use a page table format compatible with the platform. Unified MMIO
//           encapsulation covers initialization and subsequent maintenance. The order of double
//           accesses and the intermediate state must conform to hardware specifications.
ErratumMmu500582743 => CapabilityDef { id: "errata.mmu500_582743", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_MMU500_582743"), user: Implementation::NONE },

// Affected  NVIDIA T241 multi-chip platform. Reference identification requires GIC IIDR =
//           0x0402043b and SMCCC SoC ID = 0x036b0241.
// Kernel    Calculate GICD alias based on the chip owning the SPI/ESPI, centralizing handling of
//           affected distributor register accesses. Alias layout is determined by platform topology
//           and must be validated at initialization against the GICD base addresses of each chip.
ErratumT241Fabric4 => CapabilityDef { id: "errata.t241_fabric_4", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_T241_FABRIC_4"), user: Implementation::NONE },

// Affected  HiP06/07 SMMUv3. Linux uses hisilicon, broken-prefetch-cmd, or platform model
//           selection.
// Kernel    Skip faulty CMD_PREFETCH_CONFIG prefetches, retain actual configuration, translation
//           failure, and completion synchronization. May lose the performance benefit of
//           prefetching, but cannot replace necessary synchronization with defective prefetch
//           commands.
ErratumHisi161010701 => CapabilityDef { id: "errata.hisi_161010701", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_161010701"), user: Implementation::NONE },

// Affected  HiP06/07 GIC. Linux matches IIDR 0x0204043b and 0x00000000 respectively.
// Kernel    Fix ESPI and adjacent RES0 field decoding in GICD_TYPER to avoid allocating resources
//           or accessing registers for non-existent interrupts. The fix rule is applied only for
//           device matching and does not alter the capability parsing of other GICs.
ErratumHisi161010803 => CapabilityDef { id: "errata.hisi_161010803", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_161010803"), user: Implementation::NONE },

// Affected  HiP08 SMMU PMCG. Linux selects via platform/ACPI IORT model.
// Kernel    Do not write the counter initial value. Instead, compute event count from the
//           difference of read-only samples and rollover. The sampling period must prevent
//           undetectable multiple wrap-arounds. When disabled, it must also employ hisi_162001900's
//           full mitigation.
ErratumHisi162001800 => CapabilityDef { id: "errata.hisi_162001800", status: Status::Unimplemented,
 requires: &[Capability::ErratumHisi162001900], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_162001800"), user: Implementation::NONE },

// Affected  HiP08/09/09A/10/10C/11 PMCG. Specific model confirmed by platform data/firmware.
// Kernel    Use the complete disable sequence corresponding to HARDEN_DISABLE with register
//           programming to ensure the counter is actually stopped. Restore required settings upon
//           re-enable. Cannot assume statistics and interrupt sources have stopped merely by
//           writing a generic PMU disable.
ErratumHisi162001900 => CapabilityDef { id: "errata.hisi_162001900", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_HISI_162001900"), user: Implementation::NONE },

// Affected  ASR8601 GICv3 integration. Linux compatible for asr,asr8601-gic-v3.
// Kernel    Lower the MPIDR affinity level according to ASR8601 integration requirements, then
//           encode GIC SGI/SPI routing. Unified routing conversion interface. During
//           initialization, verify the CPU to GIC affinity mapping to prevent interrupts from being
//           delivered to the wrong CPU.
ErratumAsr8601001 => CapabilityDef { id: "errata.asr_8601001", status: Status::Unimplemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::constant("ERRATUM_ASR_8601001"), user: Implementation::NONE },

// Affected  Rockchip RK3399. Linux shall simultaneously verify the corresponding GIC IIDR/mask and
//           rockchip,rk3399 compatible.
// Loader    Following Linux's probing of Group 0 access permissions, if access is granted, attempt
//           to set GICD_CTLR.DS. When DS is zero, the non-secure Group 1 control bits using a
//           secure view continue to initialize.
ErratumRk3399Gic => CapabilityDef { id: "errata.rk3399_gic", status: Status::Implemented,
 requires: &[Capability::Gicv3], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Affected  TF-A matches Cortex-A53 r0p0–r0p4, where r0p2–r0p4 with REVIDR bit7 set is fixed.
// Compiler  Generate Rust target specs from built-in target, enabling LLVM's 835769 workarounds in
//           features. LLVM inserts NOPs between affected memory accesses and 64-bit integer
//           multiply-accumulate operations. This feature applies to loaders, kernels, user images,
//           and dependencies compiled with the same target. Handwritten assembly and precompiled
//           code must still satisfy the instruction sequence constraints imposed by the errata.
ErratumA53835769 => CapabilityDef { id: "errata.a53_835769", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation { target_spec_features: &["+fix-cortex-a53-835769"], ..Implementation::NONE }, user: Implementation { target_spec_features: &["+fix-cortex-a53-835769"], ..Implementation::NONE } },

// Kernel    Enable moa_harden_v1. Use data dependencies and CSDB for register ranges, IPC copy
//           lengths, checked indices and the final slot address in the root CSpace. Follow
//           hierarchical CSpace lookup and checks of IPC buffer rights, message lengths and
//           untyped memory ranges with DSB NSH and ISB. Include barrier latency in the budget
//           for each affected syscall.
// User      Applications that handle untrusted input must protect sensitive accesses within
//           their own address space.
MitigationV1 => CapabilityDef { id: "mitigations.v1", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation { compile_cfgs: &["moa_harden_v1"], ..Implementation::NONE }, user: Implementation::NONE },

// Kernel    Execute WA1 when switching user address space. WA1 is also executed when EL0 exceptions
//           involve kernel addresses. Supports CSV2 or firmware report. This core is unaffected, so
//           WA1 can be skipped. Otherwise, verify firmware supports WA1. When BHB is enabled, a
//           rollback to simultaneously mitigating both WA1 and WA3 is also possible.
MitigationV2 => CapabilityDef { id: "mitigations.v2", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Kernel    The Cortex-A72 v3a involves speculative leakage of privileged system register values.
//           Linux uses indirect vectors for VBAR_EL2 in KVM to protect the hypervisor's randomized
//           layout. Moana resides in EL1, and VBAR_EL1 points to a publicly accessible fixed-linked
//           address, so the kernel does not need to hide that address. Register protection for EL2
//           and EL3 is handled by their respective firmware or monitor software.
MitigationV3a => CapabilityDef { id: "mitigations.v3a", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Kernel    The current implementation is suitable for cores managed by firmware, such as the
//           Cortex-A72 on RK3399. During boot and power-down recovery, query ARCH_WORKAROUND_2.
//           Accept cores that are continuously mitigated or unaffected by firmware, or invoke
//           firmware-enabled and sustained mitigation. The architecture SSBS must implement PSTATE
//           and return state maintenance separately. Context switch maintains this mitigation. The
//           board type must include firmware calls in the power-down exit latency.
MitigationV4 => CapabilityDef { id: "mitigations.v4", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Kernel    The Cortex-A72 inserts eight branch loops and a memory barrier inline within the
//           existing EL0 exception entry point. This core requires firmware mitigation v2 and is
//           missing WA1. Use WA3 to simultaneously mitigate both. The cost of loops, barriers, and
//           potential firmware calls is included in the latency budget of an exception entry.
MitigationBhb => CapabilityDef { id: "mitigations.bhb", status: Status::Implemented,
 requires: &[Capability::MitigationV2], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation::NONE, user: Implementation::NONE },

// Kernel    Place DSB NSH and ISB after ERET to EL0 via moa_harden_sls. Normal and exception
//           returns directly bypass the barrier, overriding regular returns and fast IPC returns.
MitigationSls => CapabilityDef { id: "mitigations.sls", status: Status::Implemented,
 requires: &[], conflicts: &[], parameters: &[], parameters_pending: false, kernel: Implementation { compile_cfgs: &["moa_harden_sls"], ..Implementation::NONE }, user: Implementation::NONE },
}
