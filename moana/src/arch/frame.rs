// SPDX-License-Identifier: Apache-2.0

use core::{mem, ptr};

use moa_uapi::{CopyRegistersFlags, UserContext};

use super::regs::SPSR_SS;

/// EL0 的整数寄存器现场。ELR 保留硬件返回地址，SVC 的指令地址为 ELR 减 4。
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrapFrame {
    pub(crate) user: UserContext,
}

impl TrapFrame {
    pub(crate) const EMPTY: Self = Self { user: UserContext::ZERO };

    pub(crate) const FAULT_IP: usize = mem::offset_of!(Self, user) + UserContext::RESERVED_OFFSET;

    /// 异常入口保存的故障指令地址。
    #[inline(always)]
    pub(crate) const fn fault_ip(&self) -> u64 {
        // SAFETY: 保留槽是已初始化的 u64，内核异常入口将其用作 fault_ip。
        unsafe {
            ptr::from_ref(&self.user).byte_add(UserContext::RESERVED_OFFSET).cast::<u64>().read()
        }
    }

    pub(crate) const fn set_single_step(&mut self, enabled: bool) {
        if enabled {
            self.user.spsr |= SPSR_SS;
        } else {
            self.user.spsr &= !SPSR_SS;
        }
    }

    /// 按故障回复的顺序更新 PC、SP、SPSR、x0–x30 和 TLS。
    #[inline]
    pub(crate) fn write_fault_prefix(
        &mut self,
        count: usize,
        head: &[u64; 2],
        mut read: impl FnMut(usize) -> u64,
    ) {
        if count >= 1 {
            self.user.pc = head[0];
        }
        if count >= 2 {
            self.user.sp = head[1];
        }
        if count >= 3 {
            self.user.spsr = read(2);
            let gprs = (count - 3).min(self.user.x.len());
            for (index, word) in self.user.x[..gprs].iter_mut().enumerate() {
                *word = read(3 + index);
            }
        }
        if count > 34 {
            self.user.tpidr_el0 = read(34);
        }
        if count > 34 + 1 {
            self.user.tpidrro_el0 = read(34 + 1);
        }
    }

    /// 复制由 TCB 操作标志选中的寄存器。
    pub(crate) fn copy_user_registers(&mut self, source: &Self, flags: CopyRegistersFlags) {
        let frame = flags.contains(CopyRegistersFlags::TRANSFER_FRAME);
        let integer = flags.contains(CopyRegistersFlags::TRANSFER_INTEGER);
        if frame {
            self.user.pc = source.user.pc;
            self.user.sp = source.user.sp;
            self.user.spsr = source.user.spsr;
        }
        if integer {
            self.user.tpidr_el0 = source.user.tpidr_el0;
            self.user.tpidrro_el0 = source.user.tpidrro_el0;
        }
        match (frame, integer) {
            (true, true) => self.user.x.copy_from_slice(&source.user.x),
            (true, false) => {
                self.user.x[..9].copy_from_slice(&source.user.x[..9]);
                self.user.x[16..19].copy_from_slice(&source.user.x[16..19]);
                self.user.x[29..].copy_from_slice(&source.user.x[29..]);
            },
            (false, true) => {
                self.user.x[9..16].copy_from_slice(&source.user.x[9..16]);
                self.user.x[19..29].copy_from_slice(&source.user.x[19..29]);
            },
            (false, false) => {},
        }
    }

    /// 首次返回 `AArch64` EL0t，初始 SP 与 x0 均指向根任务启动信息。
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
    assert!(mem::offset_of!(TrapFrame, user.sp) == 248);
    assert!(mem::offset_of!(TrapFrame, user.pc) == 256);
    assert!(mem::offset_of!(TrapFrame, user.spsr) == 264);
    assert!(TrapFrame::FAULT_IP == 272);
    assert!(mem::offset_of!(TrapFrame, user.tpidr_el0) == 280);
    assert!(mem::offset_of!(TrapFrame, user.tpidrro_el0) == 288);
    assert!(size_of::<TrapFrame>() == 304);
};

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use super::TrapFrame;

    #[test]
    fn register_transfer_follows_user_abi_and_preserves_fault_ip() {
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
        for count in [0, 1, 2, 3, 4, 34, 35, 36] {
            let mut dest = TrapFrame::EMPTY;
            // SAFETY: 测试独占现场，内核保留槽是对齐的 u64。
            unsafe {
                ptr::from_mut(&mut dest).byte_add(TrapFrame::FAULT_IP).cast::<u64>().write(99);
            }
            dest.write_fault_prefix(count, &[32, 31], |index| {
                assert!((2..count).contains(&index));
                abi[index]
            });
            assert_eq!(dest.fault_ip(), 99);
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
