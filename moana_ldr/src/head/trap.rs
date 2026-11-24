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
            .pushsection ".trap.text", "ax"
            .p2align 11
            .global boot_vectors
            .type boot_vectors, %function
        boot_vectors:
            .set .Lboot_vector_slot, 0
            .rept 16
            mov x4, #.Lboot_vector_slot
            b .Lboot_trap_entry
            .p2align 7
            .set .Lboot_vector_slot, .Lboot_vector_slot + 1
            .endr
            .size boot_vectors, . - boot_vectors

        .Lboot_trap_entry:
            // x0 至 x3 保存异常信息，x4 保存向量槽编号，供调试器读取。
            // ESR 和 FAR 的有效性取决于异常类型。
            mrs x0, esr_el1
            mrs x1, elr_el1
            mrs x2, far_el1
            mrs x3, spsr_el1
            b {boot_panic}
            .popsection
            "#,
            boot_panic = sym __boot_panic,
        );
    }
    _ => {}
}

/// 裸机启动检查或异常失败时统一停等。
///
/// # Safety
/// 须由启动汇编在 `EL1` 或 `EL2` 跳入。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub(super) unsafe extern "C" fn __boot_panic() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            core::arch::naked_asm!("msr daifset, #0xf", "1: wfe", "wfi", "b 1b")
        }
        _ => panic!("loader boot failed"),
    }
}
