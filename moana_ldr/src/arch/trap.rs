//! 加载器的 `AArch64` 启动期异常向量与停等入口。

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        unsafe extern "C" {
            pub(super) static boot_vectors: u8;
        }

        // 向量按 EL1t、EL1h、EL0 AArch64、EL0 AArch32 分组，
        // 每组依次为同步异常、IRQ、FIQ 和 SError，每槽占 128 字节。
        core::arch::global_asm!(
            r#"
            .macro loader_ventry slot
                mov x4, #\slot
                b .Lboot_trap_entry
                .align 7
            .endm

            .pushsection ".trap.text", "ax"
            .align 11
        .global boot_vectors; .type boot_vectors, @function
        boot_vectors:
            // EL1t
            loader_ventry 0
            loader_ventry 1
            loader_ventry 2
            loader_ventry 3

            // EL1h
            loader_ventry 4
            loader_ventry 5
            loader_ventry 6
            loader_ventry 7

            // EL0 AArch64
            loader_ventry 8
            loader_ventry 9
            loader_ventry 10
            loader_ventry 11

            // EL0 AArch32
            loader_ventry 12
            loader_ventry 13
            loader_ventry 14
            loader_ventry 15
        .size boot_vectors, . - boot_vectors

        .Lboot_trap_entry:
            // ESR 和 FAR 的有效性取决于异常类型。
            mrs x0, esr_el1
            mrs x1, elr_el1
            mrs x2, far_el1
            mrs x3, spsr_el1
            b {boot_trap}
            .popsection
            "#,
            boot_trap = sym boot_trap,
        );

        extern "C" fn boot_trap(esr: u64, elr: u64, far: u64, spsr: u64, vector: usize) -> ! {
            let origin = ["EL1t", "EL1h", "EL0 AArch64", "EL0 AArch32"][(vector >> 2) & 3];
            let kind = ["synchronous exception", "IRQ", "FIQ", "SError"][vector & 3];
            panic!(
                "Unexpected {kind}
  Origin    {origin}
  Vector    {vector}

  ESR_EL1   {esr:#010x}
  ELR_EL1   {elr:#018x}
  FAR_EL1   {far:#018x}
  SPSR_EL1  {spsr:#010x}"
            );
        }
    },
    _ => {},
}

/// 解除本核对调试异常、`SError`、`IRQ` 和 `FIQ` 的屏蔽。
pub(crate) fn enable_exceptions() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 加载器在 EL1 运行，启动代码负责在异常向量就绪后调用。
            unsafe { core::arch::asm!("msr daifclr, #0xf", options(nostack, preserves_flags)) };
        },
        _ => unreachable!(),
    }
}

/// 屏蔽本核的调试异常、`SError`、`IRQ` 和 `FIQ`。
pub(crate) fn disable_exceptions() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 加载器在 EL1 运行，可以修改本核 DAIF。
            unsafe { core::arch::asm!("msr daifset, #0xf", options(nostack, preserves_flags)) };
        },
        _ => unreachable!(),
    }
}

/// 裸机启动检查或异常失败时统一停等。
///
/// # Safety
/// 裸机目标上须在 `EL1` 或 `EL2` 调用。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub(crate) unsafe extern "C" fn __boot_panic() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            core::arch::naked_asm!("msr daifset, #0xf", "1: wfe", "wfi", "b 1b")
        },
        _ => panic!("loader boot failed"),
    }
}
