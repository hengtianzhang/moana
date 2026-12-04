// SPDX-License-Identifier: Apache-2.0

use core::mem::offset_of;
use core::ptr;

use moa_uapi::UserContext;

use super::regs::SPSR_SS;

/// EL0 的整数寄存器现场。ELR 保留硬件返回地址，SVC 的指令地址为 ELR 减 4。
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrapFrame {
    pub(crate) x: [u64; 31],
    pub(crate) sp_el0: u64,
    pub(crate) elr_el1: u64,
    pub(crate) spsr_el1: u64,
    /// 用户态同步异常对应的指令地址，或 IRQ、`SError` 发生时硬件记录的返回地址。
    pub(crate) fault_ip: u64,
    pub(crate) tpidr_el0: u64,
    /// EL0 只读，异常入口沿用现场中由内核维护的值。
    pub(crate) tpidrro_el0: u64,
}

impl TrapFrame {
    pub(crate) const EMPTY: Self = Self {
        x: [0; 31],
        sp_el0: 0,
        elr_el1: 0,
        spsr_el1: 0,
        fault_ip: 0,
        tpidr_el0: 0,
        tpidrro_el0: 0,
    };

    // 每项是一个 u64 字段从现场起点算起的字下标，顺序与 UserContext 的 ABI 相同。
    const ABI_WORDS: [usize; size_of::<UserContext>() / size_of::<u64>()] = {
        let word = size_of::<u64>();
        let pc = offset_of!(Self, elr_el1) / word;
        let sp = offset_of!(Self, sp_el0) / word;
        let spsr = offset_of!(Self, spsr_el1) / word;
        let tls = offset_of!(Self, tpidr_el0) / word;
        let ro = offset_of!(Self, tpidrro_el0) / word;
        [
            pc, sp, spsr, 0, 1, 2, 3, 4, 5, 6, 7, 8, 16, 17, 18, 29, 30, 9, 10, 11, 12, 13, 14, 15,
            19, 20, 21, 22, 23, 24, 25, 26, 27, 28, tls, ro,
        ]
    };

    pub(crate) const fn set_single_step(&mut self, enabled: bool) {
        if enabled {
            self.spsr_el1 |= SPSR_SS;
        } else {
            self.spsr_el1 &= !SPSR_SS;
        }
    }

    pub(crate) const fn abi_word(&self, index: usize) -> &u64 {
        let offset = Self::ABI_WORDS[index];
        // SAFETY: 表中每项都指向已初始化且对齐的 u64 字段，借用受 self 限定。
        unsafe { &*ptr::from_ref(self).cast::<u64>().add(offset) }
    }

    pub(crate) const fn abi_word_mut(&mut self, index: usize) -> &mut u64 {
        let offset = Self::ABI_WORDS[index];
        // SAFETY: 字下标与只读访问使用同一张表，调用方独占整个现场。
        unsafe { &mut *ptr::from_mut(self).cast::<u64>().add(offset) }
    }

    /// 首次返回 `AArch64` EL0t，初始 SP 与 x0 均指向根任务启动信息。
    pub(crate) fn root(entry: u64, info: u64) -> Self {
        let mut frame = Self { elr_el1: entry, sp_el0: info, ..Self::default() };
        frame.x[0] = info;
        frame
    }
}

// 汇编从 SP 开始成对保存通用寄存器，最后一对是 x30 和 SP_EL0。
const _: () = assert!(offset_of!(TrapFrame, x) == 0);
const _: () = assert!(offset_of!(TrapFrame, sp_el0) == 31 * size_of::<u64>());
const _: () = assert!(offset_of!(TrapFrame, tpidr_el0) == offset_of!(TrapFrame, fault_ip) + 8);
const _: () = assert!(offset_of!(TrapFrame, tpidrro_el0) == offset_of!(TrapFrame, tpidr_el0) + 8);
const _: () = assert!(offset_of!(TrapFrame, spsr_el1) == offset_of!(TrapFrame, elr_el1) + 8);

#[cfg(test)]
mod tests {
    use core::array;

    use super::TrapFrame;

    #[test]
    fn register_transfer_follows_user_abi_and_preserves_fault_ip() {
        let source = TrapFrame {
            x: array::from_fn(|index| u64::try_from(index).unwrap()),
            sp_el0: 31,
            elr_el1: 32,
            spsr_el1: 33,
            fault_ip: 34,
            tpidr_el0: 35,
            tpidrro_el0: 36,
        };
        let abi = [
            32, 31, 33, 0, 1, 2, 3, 4, 5, 6, 7, 8, 16, 17, 18, 29, 30, 9, 10, 11, 12, 13, 14, 15,
            19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 35, 36,
        ];
        let mut destination = TrapFrame { fault_ip: 99, ..TrapFrame::default() };
        for (index, word) in abi.into_iter().enumerate() {
            assert_eq!(*source.abi_word(index), word);
            *destination.abi_word_mut(index) = word;
        }
        assert_eq!(destination, TrapFrame { fault_ip: 99, ..source });
    }
}
