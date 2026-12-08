//! 为 `AArch64` 裸机镜像提供内存操作的 C ABI 符号。
//!
//! `memcpy`、`memmove`、`memset`、`memcmp`、`bcmp` 和 `strlen` 均只使用通用寄存器。
//! 汇编实现来自 `Arm` 的 `optimized-routines`，适用于允许非对齐访问的普通内存。

#![no_std]

#[cfg(all(target_arch = "aarch64", target_os = "none"))]
mod aarch64;
