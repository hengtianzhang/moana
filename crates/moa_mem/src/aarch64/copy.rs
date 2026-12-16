// memcpy - copy memory area
//
// Copyright (c) 2012-2020, Arm Limited.
// SPDX-License-Identifier: MIT
//
// Source: https://github.com/ARM-software/optimized-routines/blob/afd6244a1f8d9229/string/aarch64/memcpy.S

core::arch::global_asm!(
    concat!(".macro moa_ret\nret\n", moa_barrier::sls_barrier_asm!(), "\n.endm"),
    r#"
.section .text.moa_mem_memcpy, "ax", %progbits
.p2align 4
.global memcpy, memmove
.type memcpy, %function
.type memmove, %function
memcpy:
memmove:
    // x0 和 x1 分别是目标、源地址，x2 是字节数。x0 保留原目标地址作为返回值。

    add x4, x1, x2
    add x5, x0, x2
    cmp x2, 128
    b.hi .L_memcpy_copy_long
    cmp x2, 32
    b.hi .L_memcpy_copy32_128

    cmp x2, 16
    b.lo .L_memcpy_copy16
    ldp x6, x7, [x1]
    ldp x12, x13, [x4, -16]
    stp x6, x7, [x0]
    stp x12, x13, [x5, -16]
    moa_ret

    // 8 至 15 字节用首尾两个 8 字节块，写入前先读完。
.L_memcpy_copy16:
    tbz x2, 3, .L_memcpy_copy8
    ldr x6, [x1]
    ldr x7, [x4, -8]
    str x6, [x0]
    str x7, [x5, -8]
    moa_ret

    .p2align 3

    // 4 至 7 字节用首尾两个 4 字节块。
.L_memcpy_copy8:
    tbz x2, 2, .L_memcpy_copy4
    ldr w6, [x1]
    ldr w8, [x4, -4]
    str w6, [x0]
    str w8, [x5, -4]
    moa_ret

    // 最多 3 字节，用首、中、尾字节覆盖整个范围。
.L_memcpy_copy4:
    cbz x2, .L_memcpy_copy0
    lsr x14, x2, 1
    ldrb w6, [x1]
    ldrb w10, [x4, -1]
    ldrb w8, [x1, x14]
    strb w6, [x0]
    strb w8, [x0, x14]
    strb w10, [x5, -1]
.L_memcpy_copy0:
    moa_ret

    .p2align 4

    // 33 至 128 字节先把源全部读入寄存器，允许源和目标重叠。
.L_memcpy_copy32_128:
    ldp x6, x7, [x1]
    ldp x8, x9, [x1, 16]
    ldp x10, x11, [x4, -32]
    ldp x12, x13, [x4, -16]
    cmp x2, 64
    b.hi .L_memcpy_copy128
    stp x6, x7, [x0]
    stp x8, x9, [x0, 16]
    stp x10, x11, [x5, -32]
    stp x12, x13, [x5, -16]
    moa_ret

    .p2align 4

.L_memcpy_copy128:
    ldp x14, x15, [x1, 32]
    ldp x16, x17, [x1, 48]
    cmp x2, 96
    b.ls .L_memcpy_copy96
    ldp x2, x3, [x4, -64]
    ldp x1, x4, [x4, -48]
    stp x2, x3, [x5, -64]
    stp x1, x4, [x5, -48]
.L_memcpy_copy96:
    stp x6, x7, [x0]
    stp x8, x9, [x0, 16]
    stp x14, x15, [x0, 32]
    stp x16, x17, [x0, 48]
    stp x10, x11, [x5, -32]
    stp x12, x13, [x5, -16]
    moa_ret

    .p2align 4

    // 仅在长路径检查重叠。若目标起点落在源范围内，则倒序复制。
.L_memcpy_copy_long:

    sub x14, x0, x1
    cbz x14, .L_memcpy_copy0
    cmp x14, x2
    b.lo .L_memcpy_copy_long_backwards

    ldp x12, x13, [x1]
    and x14, x0, 15
    bic x3, x0, 15
    sub x1, x1, x14
    add x2, x2, x14
    ldp x6, x7, [x1, 16]
    stp x12, x13, [x0]
    ldp x8, x9, [x1, 32]
    ldp x10, x11, [x1, 48]
    ldp x12, x13, [x1, 64]!
    subs x2, x2, 128 + 16
    b.ls .L_memcpy_copy64_from_end

    // 交替写当前块、读下一块，每轮搬运 64 字节。
.L_memcpy_loop64:
    stp x6, x7, [x3, 16]
    ldp x6, x7, [x1, 16]
    stp x8, x9, [x3, 32]
    ldp x8, x9, [x1, 32]
    stp x10, x11, [x3, 48]
    ldp x10, x11, [x1, 48]
    stp x12, x13, [x3, 64]!
    ldp x12, x13, [x1, 64]!
    subs x2, x2, 64
    b.hi .L_memcpy_loop64

    // 从末尾回取 64 字节覆盖剩余部分。
.L_memcpy_copy64_from_end:
    ldp x14, x15, [x4, -64]
    stp x6, x7, [x3, 16]
    ldp x6, x7, [x4, -48]
    stp x8, x9, [x3, 32]
    ldp x8, x9, [x4, -32]
    stp x10, x11, [x3, 48]
    ldp x10, x11, [x4, -16]
    stp x12, x13, [x3, 64]
    stp x14, x15, [x5, -64]
    stp x6, x7, [x5, -48]
    stp x8, x9, [x5, -32]
    stp x10, x11, [x5, -16]
    moa_ret

    .p2align 4

    // 先搬尾部 16 字节，对齐目标后再向低地址推进。
.L_memcpy_copy_long_backwards:
    ldp x12, x13, [x4, -16]
    and x14, x5, 15
    sub x4, x4, x14
    sub x2, x2, x14
    ldp x6, x7, [x4, -16]
    stp x12, x13, [x5, -16]
    ldp x8, x9, [x4, -32]
    ldp x10, x11, [x4, -48]
    ldp x12, x13, [x4, -64]!
    sub x5, x5, x14
    subs x2, x2, 128
    b.ls .L_memcpy_copy64_from_start

.L_memcpy_loop64_backwards:
    stp x6, x7, [x5, -16]
    ldp x6, x7, [x4, -16]
    stp x8, x9, [x5, -32]
    ldp x8, x9, [x4, -32]
    stp x10, x11, [x5, -48]
    ldp x10, x11, [x4, -48]
    stp x12, x13, [x5, -64]!
    ldp x12, x13, [x4, -64]!
    subs x2, x2, 64
    b.hi .L_memcpy_loop64_backwards

    // 从起点回取 64 字节覆盖剩余部分。
.L_memcpy_copy64_from_start:
    ldp x2, x3, [x1, 48]
    stp x6, x7, [x5, -16]
    ldp x6, x7, [x1, 32]
    stp x8, x9, [x5, -32]
    ldp x8, x9, [x1, 16]
    stp x10, x11, [x5, -48]
    ldp x10, x11, [x1]
    stp x12, x13, [x5, -64]
    stp x2, x3, [x0, 48]
    stp x6, x7, [x0, 32]
    stp x8, x9, [x0, 16]
    stp x10, x11, [x0]
    moa_ret

.size memcpy, .-memcpy
.size memmove, .-memmove
"#,
    ".purgem moa_ret",
    options(raw),
);
