//! CPU 的实现者、型号和修订信息。

use core::fmt;

moa_types::newtype! {
    /// `MIDR_EL1` 的低 32 位，记录当前核心的实现者、型号和修订号。
    pub(crate) struct CpuType(u32);
}

impl CpuType {
    /// 读取当前核心的 `MIDR_EL1`。
    pub(crate) fn read() -> Self {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let value: u32;
                // SAFETY: 加载器在 EL1 运行，此指令只读取当前核心的标识寄存器。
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

    /// 实现者编号，位 `[31:24]`。
    pub(crate) const fn implementer(self) -> u8 {
        (self.value() >> 24) as u8
    }

    /// 型号主修订号，位 `[23:20]`，用于 `rNpM` 的 `N`。
    pub(crate) const fn variant(self) -> u8 {
        ((self.value() >> 20) & 0xf) as u8
    }

    /// 实现者分配的型号编号，位 `[15:4]`。
    pub(crate) const fn part_num(self) -> u16 {
        ((self.value() >> 4) & 0xfff) as u16
    }

    /// 型号次修订号，位 `[3:0]`，用于 `rNpM` 的 `M`。
    pub(crate) const fn revision(self) -> u8 {
        (self.value() & 0xf) as u8
    }

    /// 返回已知的实现者名称。
    pub(crate) const fn implementer_name(self) -> Option<&'static str> {
        match self.implementer() {
            0x41 => Some("ARM Ltd."),
            _ => None,
        }
    }

    /// 返回已知的 CPU 型号名称。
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
