// memcmp - compare memory
//
// Copyright (c) 2013-2020, Arm Limited. SPDX-License-Identifier: MIT
//
// Source: https://github.com/ARM-software/optimized-routines/blob/e823e3abf5f89ecb/string/aarch64/memcmp.S

core::arch::global_asm!(
    r#"
.section .text.moa_mem_memcmp, "ax", %progbits
.p2align 4
.global memcmp, bcmp
.type memcmp, %function
.type bcmp, %function
memcmp:
bcmp:
    // x0 and x1 are two source addresses, x2 is the length, w0 returns the comparison result.

    subs x2, x2, 8
    b.lo .L_memcmp_less8

    ldr x3, [x0], 8
    ldr x5, [x1], 8
    cmp x3, x5
    b.ne .L_memcmp_return

    subs x2, x2, 8
    b.gt .L_memcmp_more16

    ldr x3, [x0, x2]
    ldr x5, [x1, x2]
    b .L_memcmp_return

    // Compare the first 16 bytes, then compare the remaining portions.
.L_memcmp_more16:
    ldr x3, [x0], 8
    ldr x5, [x1], 8
    cmp x3, x5
    bne .L_memcmp_return

    subs x2, x2, 16
    b.ls .L_memcmp_last_bytes

    cmp x2, 96
    b.ls .L_memcmp_loop16

    and x7, x0, 15
    add x2, x2, x7
    sub x0, x0, x7
    sub x1, x1, x7

    .p2align 4
    // Compare 16 bytes per iteration. Exit on encountering differences or when
    // remaining is 16 bytes or less.
.L_memcmp_loop16:
    ldp x3, x4, [x0], 16
    ldp x5, x6, [x1], 16
    subs x2, x2, 16
    ccmp x3, x5, 0, hi
    ccmp x4, x6, 0, eq
    b.eq .L_memcmp_loop16

    cmp x3, x5
    bne .L_memcmp_return
    mov x3, x4
    mov x5, x6
    cmp x3, x5
    bne .L_memcmp_return

.L_memcmp_last_bytes:
    add x0, x0, x2
    add x1, x1, x2
    ldp x3, x4, [x0]
    ldp x5, x6, [x1]
    cmp x3, x5
    bne .L_memcmp_return
    mov x3, x4
    mov x5, x6

    // On little-endian machines, flip byte order before comparing two words in memory byte order.
.L_memcmp_return:
.if {little_endian}
    rev x3, x3
    rev x5, x5
.endif
    cmp x3, x5
.L_memcmp_ret_eq:
    cset w0, ne
    cneg w0, w0, lo
    ret

    .p2align 4

    // When less than 8 bytes are available, first compare the complete 4-byte block, then process
    // the remaining bytes byte by byte.
.L_memcmp_less8:
    adds x2, x2, 4
    b.lo .L_memcmp_less4
    ldr w3, [x0], 4
    ldr w5, [x1], 4
    cmp w3, w5
    b.ne .L_memcmp_return
    sub x2, x2, 4
.L_memcmp_less4:
    adds x2, x2, 4
    beq .L_memcmp_ret_eq
.L_memcmp_byte_loop:
    ldrb w3, [x0], 1
    ldrb w5, [x1], 1
    subs x2, x2, 1
    ccmp w3, w5, 0, ne
    b.eq .L_memcmp_byte_loop
    sub w0, w3, w5
    ret

.size memcmp, .-memcmp
.size bcmp, .-bcmp
"#,
    little_endian = const cfg!(target_endian = "little") as u8,
);
