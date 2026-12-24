//! Hash `abc` using the `AArch64` SHA-1 extension.
//!
//! Execute compression rounds using message words expanded at compile time, and compare the result
//! with the known digest.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

const ROUNDS_PER_PHASE: usize = 20;
const ROUND_CONSTANTS: [u32; 4] = [0x5a82_7999, 0x6ed9_eba1, 0x8f1b_bcdc, 0xca62_c1d6];
const ROUNDS: usize = ROUNDS_PER_PHASE * ROUND_CONSTANTS.len();

const INITIAL: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
const EXPECTED: [u32; 5] = [0xa999_3e36, 0x4706_816a, 0xba3e_2571, 0x7850_c26c, 0x9cd0_d89d];
const ROUND_WORDS: [u32; ROUNDS] = round_words();

const fn round_words() -> [u32; ROUNDS] {
    let mut words = [0; ROUNDS];
    words[0] = u32::from_be_bytes(*b"abc\x80");
    // The last word stores the message length in bits.
    words[15] = 24;
    let mut i = 16;
    while i < ROUNDS {
        words[i] = (words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16]).rotate_left(1);
        i += 1;
    }

    let mut i = 0;
    while i < ROUNDS {
        words[i] = words[i].wrapping_add(ROUND_CONSTANTS[i / ROUNDS_PER_PHASE]);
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
        if !unsafe { boot_info() }.has_hwcap(HwCap::Sha1) {
            qruntime::println!("CPU{cpu}: SHA-1 is unavailable");
            return;
        }

        let mut state = INITIAL;
        // SAFETY: This core advertises SHA-1 and the root task has a bound FP context.
        unsafe { compress_rounds(&mut state, &ROUND_WORDS) };
        for (word, initial) in state.iter_mut().zip(&INITIAL) {
            *word = word.wrapping_add(*initial);
        }
        assert_eq!(state, EXPECTED);
        qruntime::println!("CPU{cpu}: SHA-1 digest {state:08x?}");
    });
}

unsafe fn compress_rounds(state: &mut [u32; 5], words: &[u32; ROUNDS]) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            const WORDS_PER_GROUP: usize = 4;

            macro_rules! phase {
                ($instruction:literal) => {
                    concat!(
                        "mov {groups:w}, #{groups_per_phase}\n",
                        "2:\n",
                        "ld1 {{v2.4s}}, [{words}], #{group_bytes}\n",
                        "sha1h s3, s0\n",
                        $instruction,
                        " q0, s1, v2.4s\n",
                        "fmov s1, s3\n",
                        "subs {groups:w}, {groups:w}, #1\n",
                        "b.ne 2b",
                    )
                };
            }

            // SAFETY: Verified SHA-1. State and message words read per
            // round are within array bounds.
            unsafe {
                core::arch::asm!(
                    ".arch_extension sha2",
                    "ld1 {{v0.4s}}, [{state}]",
                    "ldr s1, [{state}, #{group_bytes}]",
                    phase!("sha1c"),
                    phase!("sha1p"),
                    phase!("sha1m"),
                    phase!("sha1p"),
                    "st1 {{v0.4s}}, [{state}]",
                    "str s1, [{state}, #{group_bytes}]",
                    state = in(reg) state.as_mut_ptr(),
                    words = inout(reg) words.as_ptr() => _,
                    groups = out(reg) _,
                    groups_per_phase = const (ROUNDS_PER_PHASE / WORDS_PER_GROUP),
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
