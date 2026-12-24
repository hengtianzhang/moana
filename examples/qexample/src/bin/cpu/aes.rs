//! Encrypt one AES-128 block with `AESE` and `AESMC`.
//!
//! Check `HwCap::Aes`, use precomputed round keys and compare the
//! ciphertext with the expected block.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use moana_std::moa::sizes::Sizes;
use qsupport::boot_info;

const BLOCK_BYTES: usize = usize::SZ_16;
const ROUNDS: u32 = 10;

const PLAINTEXT: [u8; BLOCK_BYTES] = 0x0011_2233_4455_6677_8899_aabb_ccdd_eeff_u128.to_be_bytes();
const CIPHERTEXT: [u8; BLOCK_BYTES] = 0x69c4_e0d8_6a7b_0430_d8cd_b780_70b4_c55a_u128.to_be_bytes();
const ROUND_KEYS: [[u8; BLOCK_BYTES]; ROUNDS as usize + 1] = [
    0x0001_0203_0405_0607_0809_0a0b_0c0d_0e0f_u128.to_be_bytes(),
    0xd6aa_74fd_d2af_72fa_daa6_78f1_d6ab_76fe_u128.to_be_bytes(),
    0xb692_cf0b_643d_bdf1_be9b_c500_6830_b3fe_u128.to_be_bytes(),
    0xb6ff_744e_d2c2_c9bf_6c59_0cbf_0469_bf41_u128.to_be_bytes(),
    0x47f7_f7bc_9535_3e03_f96c_32bc_fd05_8dfd_u128.to_be_bytes(),
    0x3caa_a3e8_a99f_9deb_50f3_af57_adf6_22aa_u128.to_be_bytes(),
    0x5e39_0f7d_f7a6_9296_a755_3dc1_0aa3_1f6b_u128.to_be_bytes(),
    0x14f9_701a_e35f_e28c_440a_df4d_4ea9_c026_u128.to_be_bytes(),
    0x4743_8735_a41c_65b9_e016_baf4_aebf_7ad2_u128.to_be_bytes(),
    0x5499_32d1_f085_5768_1093_ed9c_be2c_974e_u128.to_be_bytes(),
    0x1311_1d7f_e394_4a17_f307_a78b_4d2b_30c5_u128.to_be_bytes(),
];

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: The root task entry in this example receives the boot
        // block delivered by the kernel.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Aes) {
            qruntime::println!("CPU{cpu}: AES is unavailable");
            return;
        }

        let mut ciphertext = [0; BLOCK_BYTES];
        // SAFETY: This core advertises AES and the root task has a bound FP context.
        unsafe { encrypt_block(&PLAINTEXT, &ROUND_KEYS, &mut ciphertext) };
        assert_eq!(ciphertext, CIPHERTEXT);
        qruntime::println!("CPU{cpu}: AES-128 ciphertext {ciphertext:02x?}");
    });
}

unsafe fn encrypt_block(
    plaintext: &[u8; BLOCK_BYTES],
    round_keys: &[[u8; BLOCK_BYTES]; ROUNDS as usize + 1],
    ciphertext: &mut [u8; BLOCK_BYTES],
) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: Verified AES. Buffer and round key sizes are guaranteed by array type.
            unsafe {
                core::arch::asm!(
                    ".arch_extension aes",
                    "ld1 {{v0.16b}}, [{plaintext}]",
                    "2:",
                    "ld1 {{v1.16b}}, [{round_keys}], #{block_bytes}",
                    "aese v0.16b, v1.16b",
                    "aesmc v0.16b, v0.16b",
                    "subs {rounds:w}, {rounds:w}, #1",
                    "b.ne 2b",
                    "ld1 {{v1.16b}}, [{round_keys}], #{block_bytes}",
                    "aese v0.16b, v1.16b",
                    "ld1 {{v1.16b}}, [{round_keys}]",
                    "eor v0.16b, v0.16b, v1.16b",
                    "st1 {{v0.16b}}, [{ciphertext}]",
                    plaintext = in(reg) plaintext.as_ptr(),
                    round_keys = inout(reg) round_keys.as_ptr() => _,
                    ciphertext = in(reg) ciphertext.as_mut_ptr(),
                    rounds = inout(reg) (ROUNDS - 1) => _,
                    block_bytes = const BLOCK_BYTES,
                    out("v0") _,
                    out("v1") _,
                    options(nostack),
                );
            }
        },
        _ => {
            let _ = (plaintext, round_keys, ciphertext);
            unreachable!()
        },
    }
}
