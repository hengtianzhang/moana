//! Compute the SHA-256 digest of `abc` using the `AArch64` SHA-2 extension.
//!
//! Execute compression rounds using message words expanded at compile time, and compare the result
//! with the known digest.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

const ROUNDS: usize = 64;
const ROUND_CONSTANTS: [u32; ROUNDS] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const INITIAL: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];
const EXPECTED: [u32; 8] = [
    0xba78_16bf,
    0x8f01_cfea,
    0x4141_40de,
    0x5dae_2223,
    0xb003_61a3,
    0x9617_7a9c,
    0xb410_ff61,
    0xf200_15ad,
];
const ROUND_WORDS: [u32; ROUNDS] = round_words();

const fn round_words() -> [u32; ROUNDS] {
    let mut words = [0; ROUNDS];
    words[0] = u32::from_be_bytes(*b"abc\x80");
    // The last word stores the message length in bits.
    words[15] = 24;
    let mut i = 16;
    while i < ROUNDS {
        let x = words[i - 15];
        let y = words[i - 2];
        let sigma0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let sigma1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        words[i] =
            words[i - 16].wrapping_add(sigma0).wrapping_add(words[i - 7]).wrapping_add(sigma1);
        i += 1;
    }

    let mut i = 0;
    while i < ROUNDS {
        words[i] = words[i].wrapping_add(ROUND_CONSTANTS[i]);
        i += 1;
    }
    words
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: The root task entry in this example receives the boot
        // block delivered by the kernel.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Sha2) {
            qruntime::println!("CPU{cpu}: SHA-256 is unavailable");
            return;
        }

        let mut state = INITIAL;
        // SAFETY: This core advertises SHA-256 and the root task has a bound FP context.
        unsafe { compress_rounds(&mut state, &ROUND_WORDS) };
        for (word, initial) in state.iter_mut().zip(&INITIAL) {
            *word = word.wrapping_add(*initial);
        }
        assert_eq!(state, EXPECTED);
        qruntime::println!("CPU{cpu}: SHA-256 digest {state:08x?}");
    });
}

unsafe fn compress_rounds(state: &mut [u32; 8], words: &[u32; ROUNDS]) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            const WORDS_PER_GROUP: usize = 4;

            // SAFETY: Verified SHA-256. State and message words read per
            // round are within array bounds.
            unsafe {
                core::arch::asm!(
                    ".arch_extension sha2",
                    "ld1 {{v0.4s, v1.4s}}, [{state}]",
                    "mov {groups:w}, #{group_count}",
                    "2:",
                    "ld1 {{v2.4s}}, [{words}], #{group_bytes}",
                    "mov v3.16b, v0.16b",
                    "sha256h q0, q1, v2.4s",
                    "sha256h2 q1, q3, v2.4s",
                    "subs {groups:w}, {groups:w}, #1",
                    "b.ne 2b",
                    "st1 {{v0.4s, v1.4s}}, [{state}]",
                    state = in(reg) state.as_mut_ptr(),
                    words = inout(reg) words.as_ptr() => _,
                    groups = out(reg) _,
                    group_count = const (ROUNDS / WORDS_PER_GROUP),
                    group_bytes = const (WORDS_PER_GROUP * size_of::<u32>()),
                    out("v0") _,
                    out("v1") _,
                    out("v2") _,
                    out("v3") _,
                    options(nostack),
                );
            }
        },
        _ => {
            let _ = (state, words);
            unreachable!()
        },
    }
}
