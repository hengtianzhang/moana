// SPDX-License-Identifier: Apache-2.0
//! Shared definitions for the PSCI firmware interface.

use moa_types::repr_enum;

/// PSCI 0.2 version query result.
pub const PSCI_0_2: i32 = 2;

repr_enum! {
    /// Mandatory operations of PSCI. Operations involving physical addresses use a
    /// 64-bit calling convention.
    pub enum PsciFunction: u32 {
        /// Query firmware version.
        Version = 0x8400_0000,
        /// Request this core to suspend.
        Suspend = 0xc400_0001,
        /// This core is being shutdown.
        Off = 0x8400_0002,
        /// Start the target core.
        On = 0xc400_0003,
        /// Query the target core's logical power state.
        Affinity = 0xc400_0004,
        /// Shut down the entire system.
        SystemOff = 0x8400_0008,
        /// Cold reset of the entire system.
        SystemReset = 0x8400_0009,
        /// Required since PSCI 1.0 to identify the `CPU_SUSPEND` parameter format.
        Features = 0x8400_000a,
    }
}

repr_enum! {
    /// `SMCCC` architecture-aware mitigation calls, used as parameters to
    /// `ARCH_FEATURES` during query.
    pub enum SmcccWorkaround: u32 {
        /// Clear the branch predictor.
        BranchPredictor = 0x8000_8000,
        /// Control speculative store bypass.
        StoreBypass = 0x8000_7fff,
        /// Clean branch history and branch predictor.
        BranchHistory = 0x8000_3fff,
    }
}

/// The firmware-conventioned PSCI conduit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PsciConduit {
    /// Via `SMC` call.
    Smc,
    /// Via `HVC` call.
    Hvc,
}

impl PsciConduit {
    /// Returns the name of the device tree `method` property used.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Smc => "smc",
            Self::Hvc => "hvc",
        }
    }

    /// Query and validate firmware version, return the raw encoding of PSCI
    /// major and minor versions.
    ///
    /// # Errors
    ///
    /// Return the firmware's raw result if the query fails or the version is below 0.2.
    ///
    /// # Safety
    ///
    /// The caller must use the platform-specified channel from firmware-supported privileged state.
    #[inline(always)]
    pub unsafe fn validate_version(self) -> Result<u32, i32> {
        // SAFETY: Caller has selected a valid channel. PSCI_VERSION has no parameters.
        let version = unsafe { self.invoke(PsciFunction::Version, 0, 0, 0) };
        if version >= PSCI_0_2 { Ok(version.cast_unsigned()) } else { Err(version) }
    }

    /// Execute PSCI operation on the channel specified by the board type.
    ///
    /// # Safety
    ///
    /// The caller must satisfy the power, memory, and entry conventions for the feature at the
    /// appropriate privilege level.
    #[inline]
    pub unsafe fn invoke(self, function: PsciFunction, a: u64, b: u64, c: u64) -> i32 {
        if matches!(function, PsciFunction::On | PsciFunction::Off | PsciFunction::Suspend) {
            moa_barrier::system_complete();
        }
        // SAFETY: The caller satisfies the PSCI function calling convention.
        unsafe { self.call(function.value(), a, b, c) }
    }

    /// Query the architecture mitigations via `SMCCC` `ARCH_FEATURES` for this core.
    ///
    /// # Safety
    ///
    /// The caller must use the platform-specified `SMCCC` channel from privileged mode.
    pub unsafe fn workaround_status(self, workaround: SmcccWorkaround) -> i32 {
        const ARCH_FEATURES: u32 = 0x8000_0001;

        // SAFETY: The caller has selected a valid firmware channel, with parameters defined by the
        // architecture-specific call number.
        unsafe { self.call(ARCH_FEATURES, u64::from(workaround.value()), 0, 0) }
    }

    /// Execute architecture mitigations confirmed as available.
    ///
    /// # Safety
    ///
    /// The caller must first verify that this core supports the firmware call and use the
    /// platform-specified channel.
    #[inline]
    pub unsafe fn apply_workaround(self, workaround: SmcccWorkaround) {
        let enable = u64::from(matches!(workaround, SmcccWorkaround::StoreBypass));
        // SAFETY: The caller has verified the firmware interface for this mitigation, and WA2
        // enables the mitigation using parameter 1.
        unsafe { self.call(workaround.value(), enable, 0, 0) };
    }

    #[inline]
    unsafe fn call(self, function: u32, a: u64, b: u64, c: u64) -> i32 {
        core::cfg_select! {
            all(target_arch = "aarch64", target_os = "none") => {
                use core::arch::asm;

                let result: i32;
                macro_rules! invoke {
                    ($op:literal) => {
                        unsafe { asm!($op, inlateout("w0") function => result,
                            inlateout("x1") a => _, inlateout("x2") b => _, inlateout("x3") c => _,
                            clobber_abi("C"), options(nostack)) }
                    };
                }
                match self {
                    Self::Hvc => invoke!("hvc #0"),
                    Self::Smc => invoke!("smc #0"),
                }
                result
            },
            _ => {
                let _ = (self, function, a, b, c);
                unreachable!()
            },
        }
    }
}
