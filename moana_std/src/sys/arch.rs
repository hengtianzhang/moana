//! `AArch64` syscall 原语，按实际使用的输入、输出寄存器选择。
//! 所有原语保留内存影响声明，防止编译器把共享内存访问移过 SVC。
//! 其他目标保留相同签名，调用时触发 panic。

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
use core::arch::asm;
use core::cfg_select;

/// 无参数、无返回值的调用；调用者须保证内核保留全部参数寄存器。
#[inline(always)]
pub(super) unsafe fn syscall0(nr: i64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 调用者保证编号与无参数、无返回值的 ABI 匹配。
            unsafe { asm!("svc #0", in("x8") nr, options(nostack)) };
        }
        _ => {
            let _ = nr;
            unreachable!()
        }
    }
}

/// x0 传入一个参数，无返回值；调用者须保证内核保留参数寄存器。
#[inline(always)]
pub(super) unsafe fn syscall1(nr: i64, a0: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    in("x0") a0,
                    in("x8") nr,
                    options(nostack),
                );
            }
        }
        _ => {
            let _ = (nr, a0);
            unreachable!()
        }
    }
}

/// x0 传入一个参数并返回结果，其余寄存器须由内核保持。
#[inline(always)]
pub(super) unsafe fn syscall1_1out(nr: i64, a0: u64) -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let r0: u64;
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0,
                    in("x8") nr,
                    options(nostack),
                );
            }
            r0
        }
        _ => {
            let _ = (nr, a0);
            unreachable!()
        }
    }
}

/// x0 传入一个参数，x0–x5 返回结果；其余返回寄存器无需准备输入。
#[inline(always)]
pub(super) unsafe fn syscall1_6out(nr: i64, a0: u64) -> (u64, u64, u64, u64, u64, u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let (r0, r1, r2, r3, r4, r5): (u64, u64, u64, u64, u64, u64);
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0,
                    lateout("x1") r1,
                    lateout("x2") r2,
                    lateout("x3") r3,
                    lateout("x4") r4,
                    lateout("x5") r5,
                    in("x8") nr,
                    options(nostack),
                );
            }
            (r0, r1, r2, r3, r4, r5)
        }
        _ => {
            let _ = (nr, a0);
            unreachable!()
        }
    }
}

/// x0 和 x6 传入参数，x0–x5 返回结果；a6 明确对应稀疏的 x6 输入。
#[inline(always)]
pub(super) unsafe fn syscall1_x6_6out(nr: i64, a0: u64, a6: u64) -> (u64, u64, u64, u64, u64, u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let (r0, r1, r2, r3, r4, r5): (u64, u64, u64, u64, u64, u64);
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0,
                    lateout("x1") r1,
                    lateout("x2") r2,
                    lateout("x3") r3,
                    lateout("x4") r4,
                    lateout("x5") r5,
                    in("x6") a6,
                    in("x8") nr,
                    options(nostack),
                );
            }
            (r0, r1, r2, r3, r4, r5)
        }
        _ => {
            let _ = (nr, a0, a6);
            unreachable!()
        }
    }
}

/// x0–x5 传入六个参数，无返回值；调用者须保证内核保留参数寄存器。
#[inline(always)]
pub(super) unsafe fn syscall6(nr: i64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 调用者保证编号和参数符合 ABI，并维护内核访问内存所需的安全条件。
            unsafe {
                asm!(
                    "svc #0",
                    in("x0") a0, in("x1") a1,
                    in("x2") a2, in("x3") a3,
                    in("x4") a4, in("x5") a5,
                    in("x8") nr,
                    options(nostack),
                );
            }
        }
        _ => {
            let _ = (nr, a0, a1, a2, a3, a4, a5);
            unreachable!()
        }
    }
}

/// x0–x5 传入六个参数并返回六个结果。
#[inline(always)]
pub(super) unsafe fn syscall6_6out(
    nr: i64,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
) -> (u64, u64, u64, u64, u64, u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let (r0, r1, r2, r3, r4, r5): (u64, u64, u64, u64, u64, u64);
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0,
                    inout("x1") a1 => r1,
                    inout("x2") a2 => r2,
                    inout("x3") a3 => r3,
                    inout("x4") a4 => r4,
                    inout("x5") a5 => r5,
                    in("x8") nr,
                    options(nostack),
                );
            }
            (r0, r1, r2, r3, r4, r5)
        }
        _ => {
            let _ = (nr, a0, a1, a2, a3, a4, a5);
            unreachable!()
        }
    }
}

/// x0–x6 传入七个参数，x0–x5 返回六个结果。
#[expect(clippy::too_many_arguments, reason = "独立参数逐一对应输入寄存器，便于核对调用约定")]
#[inline(always)]
pub(super) unsafe fn syscall7_6out(
    nr: i64,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
) -> (u64, u64, u64, u64, u64, u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let (r0, r1, r2, r3, r4, r5): (u64, u64, u64, u64, u64, u64);
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0,
                    inout("x1") a1 => r1,
                    inout("x2") a2 => r2,
                    inout("x3") a3 => r3,
                    inout("x4") a4 => r4,
                    inout("x5") a5 => r5,
                    in("x6") a6,
                    in("x8") nr,
                    options(nostack),
                );
            }
            (r0, r1, r2, r3, r4, r5)
        }
        _ => {
            let _ = (nr, a0, a1, a2, a3, a4, a5, a6);
            unreachable!()
        }
    }
}

/// x0–x5 和 x7 传入参数，x0–x5 返回结果；a7 明确对应稀疏的 x7 输入。
#[expect(clippy::too_many_arguments, reason = "独立参数逐一对应输入寄存器，便于核对调用约定")]
#[inline(always)]
pub(super) unsafe fn syscall6_x7_6out(
    nr: i64,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a7: u64,
) -> (u64, u64, u64, u64, u64, u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let (r0, r1, r2, r3, r4, r5): (u64, u64, u64, u64, u64, u64);
            // SAFETY: 调用者保证编号和参数符合本原语的寄存器及内存访问契约。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0,
                    inout("x1") a1 => r1,
                    inout("x2") a2 => r2,
                    inout("x3") a3 => r3,
                    inout("x4") a4 => r4,
                    inout("x5") a5 => r5,
                    in("x7") a7,
                    in("x8") nr,
                    options(nostack),
                );
            }
            (r0, r1, r2, r3, r4, r5)
        }
        _ => {
            let _ = (nr, a0, a1, a2, a3, a4, a5, a7);
            unreachable!()
        }
    }
}

/// a0–a7 对应 x0–x7，返回元组依次对应 x0–x5。
#[expect(clippy::too_many_arguments, reason = "独立参数逐一对应输入寄存器，便于核对调用约定")]
#[inline(always)]
pub(super) unsafe fn syscall8_6out(
    nr: i64,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
) -> (u64, u64, u64, u64, u64, u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let (r0, r1, r2, r3, r4, r5): (u64, u64, u64, u64, u64, u64);
            // SAFETY: 调用者保证编号和参数符合 ABI，并维护内核访问内存所需的安全条件。
            // 不使用 nomem 或 readonly，防止编译器把 IPC 内存访问移过 SVC。
            unsafe {
                asm!(
                    "svc #0",
                    inout("x0") a0 => r0, inout("x1") a1 => r1,
                    inout("x2") a2 => r2, inout("x3") a3 => r3,
                    inout("x4") a4 => r4, inout("x5") a5 => r5,
                    in("x6") a6, in("x7") a7, in("x8") nr,
                    options(nostack),
                );
            }
            (r0, r1, r2, r3, r4, r5)
        }
        _ => {
            let _ = (nr, a0, a1, a2, a3, a4, a5, a6, a7);
            unreachable!()
        }
    }
}
