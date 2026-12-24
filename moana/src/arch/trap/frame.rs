// SPDX-License-Identifier: Apache-2.0

use core::mem;

use moa_uapi::UserContext;

use super::status::{SPSR_NZCV, SPSR_SS};
use crate::arch::INSTRUCTION_BYTES;

/// Integer registers in EL0 context. ELR holds the hardware return address. The instruction address
/// for SVC is ELR minus 4.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrapFrame {
    pub(crate) user: UserContext,
}

impl TrapFrame {
    pub(crate) const EMPTY: Self = Self { user: UserContext::ZERO };

    /// Byte offset of user link register x30 in context.
    pub(super) const LR: usize = mem::offset_of!(Self, user.x) + 30 * size_of::<u64>();
    pub(super) const PC: usize = mem::offset_of!(Self, user.pc);
    pub(super) const TPIDR_EL0: usize = mem::offset_of!(Self, user.tpidr_el0);

    /// The SVC entry preserves the ELR pointing to the next user instruction, at least one
    /// instruction length.
    #[inline(always)]
    pub(crate) const fn syscall_pc(&self) -> u64 {
        self.user.pc - INSTRUCTION_BYTES
    }

    /// Only retain the user-provided NZCV, and return `AArch64` `EL0t` according to the kernel's
    /// single-step configuration.
    pub(crate) const fn sanitize_spsr(&mut self, single_step: bool) {
        let stepping = if single_step { SPSR_SS } else { 0 };
        self.user.spsr = (self.user.spsr & SPSR_NZCV) | stepping;
    }

    pub(crate) const fn set_single_step(&mut self, enabled: bool) {
        if enabled {
            self.user.spsr |= SPSR_SS;
        } else {
            self.user.spsr &= !SPSR_SS;
        }
    }

    /// Update PC, SP, SPSR, x0–x30, and TLS in the order specified by the fault reply.
    #[inline]
    pub(crate) fn write_fault_prefix(&mut self, head: &[u64], tail: &[u64]) {
        if let Some(&pc) = head.first() {
            self.user.pc = pc;
        }
        if let Some(&sp) = head.get(1) {
            self.user.sp = sp;
        }
        if let Some(&spsr) = head.get(2) {
            self.user.spsr = spsr;
        }
        if let Some(&x0) = head.get(3) {
            self.user.x[0] = x0;
        }
        let (gprs, tls) = tail.split_at(tail.len().min(self.user.x.len() - 1));
        self.user.x[1..=gprs.len()].copy_from_slice(gprs);
        if let Some(&tpidr_el0) = tls.first() {
            self.user.tpidr_el0 = tpidr_el0;
        }
        if let Some(&tpidrro_el0) = tls.get(1) {
            self.user.tpidrro_el0 = tpidrro_el0;
        }
    }

    /// On first return to `AArch64` `EL0t`, initial SP and x0 both point to root
    /// task startup information.
    pub(crate) const fn root(entry: u64, info: u64) -> Self {
        let mut frame = Self::EMPTY;
        frame.user.pc = entry;
        frame.user.sp = info;
        frame.user.x[0] = info;
        frame
    }
}

const _: () = {
    assert!(mem::offset_of!(TrapFrame, user.x) == 0);
    assert!(TrapFrame::LR == 240);
    assert!(mem::offset_of!(TrapFrame, user.sp) == 248);
    assert!(TrapFrame::PC == 256);
    assert!(mem::offset_of!(TrapFrame, user.spsr) == 264);
    assert!(TrapFrame::TPIDR_EL0 == 280);
    assert!(mem::offset_of!(TrapFrame, user.tpidrro_el0) == 288);
    assert!(size_of::<TrapFrame>() == 304);
};

#[cfg(test)]
mod tests {
    use core::array;

    use super::TrapFrame;

    #[test]
    fn sanitize_spsr_keeps_only_nzcv_and_kernel_step() {
        let mut frame = TrapFrame::EMPTY;
        frame.user.spsr = 0xffff_ffff_afff_ffff;
        frame.sanitize_spsr(false);
        assert_eq!(frame.user.spsr, 0xa000_0000);

        frame.sanitize_spsr(true);
        assert_eq!(frame.user.spsr, 0xa020_0000);
    }

    #[test]
    fn register_transfer_follows_user_abi() {
        let mut source = TrapFrame::EMPTY;
        source.user.x = array::from_fn(|index| u64::try_from(index).unwrap());
        source.user.sp = 31;
        source.user.pc = 32;
        source.user.spsr = 33;
        source.user.tpidr_el0 = 35;
        source.user.tpidrro_el0 = 36;
        let abi = [
            32, 31, 33, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
            21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 35, 36,
        ];
        for count in 0_usize..=abi.len() {
            let mut dest = TrapFrame::EMPTY;
            let (head, tail) = abi[..count].split_at(count.min(4));
            dest.write_fault_prefix(head, tail);
            assert_eq!(dest.user.pc, if count > 0 { source.user.pc } else { 0 });
            assert_eq!(dest.user.sp, if count > 1 { source.user.sp } else { 0 });
            assert_eq!(dest.user.spsr, if count > 2 { source.user.spsr } else { 0 });
            for (index, &word) in dest.user.x.iter().enumerate() {
                assert_eq!(word, if count > index + 3 { source.user.x[index] } else { 0 });
            }
            assert_eq!(dest.user.tpidr_el0, if count > 34 { source.user.tpidr_el0 } else { 0 });
            assert_eq!(dest.user.tpidrro_el0, if count > 35 { source.user.tpidrro_el0 } else { 0 });
        }
    }
}
