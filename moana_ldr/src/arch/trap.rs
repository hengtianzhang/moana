//! The `AArch64` loader's startup exception vectors and stop-and-wait entry point.

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        unsafe extern "C" {
            pub(super) static boot_vectors: u8;
        }

        // Vectors are grouped by EL1t, `EL1h`, EL0 `AArch64`, and EL0 AArch32, in sequence for
        // synchronous exceptions, IRQ, FIQ, and SError, with each slot occupying 128 bytes.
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

            // `EL1h`
            loader_ventry 4
            loader_ventry 5
            loader_ventry 6
            loader_ventry 7

            // EL0 `AArch64`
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
            // The validity of ESR and FAR depends on the exception type.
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

/// Unmask debugging exceptions, `SError`, `IRQ`, and `FIQ` for this core.
pub(crate) fn enable_exceptions() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The loader runs at EL1 and is invoked by the startup code after the exception
            // vectors are ready.
            unsafe { core::arch::asm!("msr daifclr, #0xf", options(nostack, preserves_flags)) };
        },
        _ => unreachable!(),
    }
}

/// Mask debug exceptions, `SError`, `IRQ`, and `FIQ` for this core.
pub(crate) fn disable_exceptions() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The loader runs at EL1 and can modify this core's DAIF.
            unsafe { core::arch::asm!("msr daifset, #0xf", options(nostack, preserves_flags)) };
        },
        _ => unreachable!(),
    }
}

/// Halt on bare-metal boot check failures and fatal exceptions.
///
/// # Safety
///
/// The bare-metal target must make a call from EL1 or EL2.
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
