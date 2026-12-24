//! Provide C ABI symbols for memory operations in `AArch64` bare-metal images.
//!
//! `memcpy`, `memmove`, `memset`, `memcmp`, `bcmp`, and `strlen` all use only general-purpose
//! registers. Assembly implementation from `Arm`'s `optimized-routines`, for ordinary memory
//! allowing unaligned accesses.

#![no_std]

#[cfg(all(target_arch = "aarch64", target_os = "none"))]
mod aarch64;
