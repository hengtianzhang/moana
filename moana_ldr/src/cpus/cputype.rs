//! CPU implementer, model, and revision information.

use core::fmt;

moa_types::newtype! {
    /// The low 32 bits of `MIDR_EL1` record the implementer, part number, and revision number of
    /// the current core.
    pub(crate) struct CpuType(u32);
}

impl CpuType {
    /// Read the `MIDR_EL1` of the current core.
    pub(crate) fn read() -> Self {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let value: u32;
                // SAFETY: The loader runs at EL1 and this instruction only reads the identifier
                // register of the current core.
                unsafe {
                    core::arch::asm!(
                        "mrs {value:x}, midr_el1",
                        value = out(reg) value,
                        options(nomem, nostack, preserves_flags),
                    );
                }
                Self::from(value)
            },
            _ => unreachable!("MIDR_EL1 requires an AArch64 bare-metal softfloat target"),
        }
    }

    /// Implementer ID, bits `[31:24]`.
    pub(crate) const fn implementer(self) -> u8 {
        (self.value() >> 24) as u8
    }

    /// Model major revision number, bits `[23:20]`, used for `rNpM`'s `N`.
    pub(crate) const fn variant(self) -> u8 {
        ((self.value() >> 20) & 0xf) as u8
    }

    /// Model number assigned by the implementer, bits `[15:4]`.
    pub(crate) const fn part_num(self) -> u16 {
        ((self.value() >> 4) & 0xfff) as u16
    }

    /// Revision subnumber, bits `[3:0]`, used for `rNpM`'s `M`.
    pub(crate) const fn revision(self) -> u8 {
        (self.value() & 0xf) as u8
    }

    /// Return the name of the known implementer.
    pub(crate) const fn implementer_name(self) -> Option<&'static str> {
        match self.implementer() {
            0x41 => Some("ARM Ltd."),
            _ => None,
        }
    }

    /// Return the known CPU model name.
    pub(crate) const fn model_name(self) -> Option<&'static str> {
        match (self.implementer(), self.part_num()) {
            (0x41, 0xd03) => Some("Cortex-A53"),
            (0x41, 0xd05) => Some("Cortex-A55"),
            (0x41, 0xd08) => Some("Cortex-A72"),
            (0x41, 0xd0b) => Some("Cortex-A76"),
            _ => None,
        }
    }
}

impl fmt::Display for CpuType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.implementer_name(), self.model_name()) {
            (Some(implementer), Some(model)) => {
                write!(f, "{implementer} {model} r{}p{}", self.variant(), self.revision())
            },
            _ => write!(f, "MIDR_EL1={:#010x}", self.value()),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::format;

    use super::CpuType;

    #[test]
    fn formats_cpu_model_and_revision() {
        for (midr, expected) in [
            (0x410f_d034, "ARM Ltd. Cortex-A53 r0p4"),
            (0x412f_d050, "ARM Ltd. Cortex-A55 r2p0"),
            (0x410f_d080, "ARM Ltd. Cortex-A72 r0p0"),
            (0x414f_d0b0, "ARM Ltd. Cortex-A76 r4p0"),
            (0x510f_d034, "MIDR_EL1=0x510fd034"),
            (0x410f_fff4, "MIDR_EL1=0x410ffff4"),
        ] {
            let cpu = CpuType::from(midr);
            assert_eq!(format!("{cpu}"), expected);
        }
    }
}
