// strlen - calculate the length of a string
//
// Copyright (c) 2013, Arm Limited. SPDX-License-Identifier: MIT
//
// Source: https://github.com/ARM-software/optimized-routines/blob/98e4d6a5c13c8e54/string/aarch64/strlen.S

core::arch::global_asm!(
    r#"
.equ STRLEN_REP8_01, 0x0101010101010101
.equ STRLEN_REP8_7f, 0x7f7f7f7f7f7f7f7f
.equ STRLEN_REP8_80, 0x8080808080808080
.equ MIN_PAGE_SIZE, 4096

.section .text.moa_mem_strlen, "ax", %progbits
.p2align 4
.global strlen
.type strlen, %function
strlen:
    // x0 is the source address and return length, x1 is the scan cursor, x2
    // and x3 hold the read word.
    and x4, x0, MIN_PAGE_SIZE - 1
    mov x8, STRLEN_REP8_01
    cmp x4, MIN_PAGE_SIZE - 16
    b.gt .L_strlen_page_cross
    ldp x2, x3, [x0]
.if !{little_endian}

    rev x2, x2
    rev x3, x3
.endif
    sub x4, x2, x8
    orr x5, x2, STRLEN_REP8_7f
    sub x6, x3, x8
    orr x7, x3, STRLEN_REP8_7f
    bics x4, x4, x5
    bic x5, x6, x7
    ccmp x5, 0, 0, eq
    beq .L_strlen_main_loop_entry

    csel x4, x4, x5, cc
    mov x0, 8
    rev x4, x4
    clz x4, x4
    csel x0, xzr, x0, cc
    add x0, x0, x4, lsr 3
    ret

    .p2align 4
.L_strlen_main_loop_entry:
    bic x1, x0, 15
    sub x1, x1, 16
    // Fast NUL detection scans 32 bytes per iteration, with non-ASCII bytes
    // handled by precise detection.
.L_strlen_main_loop:
    ldp x2, x3, [x1, 32]!
.L_strlen_page_cross_entry:
    sub x4, x2, x8
    sub x6, x3, x8
    orr x5, x4, x6
    tst x5, x8, lsl 7
    bne 1f
    ldp x2, x3, [x1, 16]
    sub x4, x2, x8
    sub x6, x3, x8
    orr x5, x4, x6
    tst x5, x8, lsl 7
    beq .L_strlen_main_loop
    add x1, x1, 16
1:

    orr x5, x2, STRLEN_REP8_7f
    orr x7, x3, STRLEN_REP8_7f
    bics x4, x4, x5
    bic x5, x6, x7
    ccmp x5, 0, 0, eq
    beq .L_strlen_nonascii_loop

    // Combine the results for both words to locate the first NUL in memory.
.L_strlen_tail:
.if !{little_endian}

    csel x2, x2, x3, cc
    rev x2, x2
    sub x4, x2, x8
    orr x5, x2, STRLEN_REP8_7f
    bic x4, x4, x5
.else
    csel x4, x4, x5, cc
.endif
    sub x0, x1, x0
    rev x4, x4
    add x5, x0, 8
    clz x4, x4
    csel x0, x0, x5, cc
    add x0, x0, x4, lsr 3
    ret

    // Precisely detect usage of (x - 0x01…) & ~(x | 0x7f…).
.L_strlen_nonascii_loop:
    ldp x2, x3, [x1, 16]!
    sub x4, x2, x8
    orr x5, x2, STRLEN_REP8_7f
    sub x6, x3, x8
    orr x7, x3, STRLEN_REP8_7f
    bics x4, x4, x5
    bic x5, x6, x7
    ccmp x5, 0, 0, eq
    bne .L_strlen_tail
    ldp x2, x3, [x1, 16]!
    sub x4, x2, x8
    orr x5, x2, STRLEN_REP8_7f
    sub x6, x3, x8
    orr x7, x3, STRLEN_REP8_7f
    bics x4, x4, x5
    bic x5, x6, x7
    ccmp x5, 0, 0, eq
    beq .L_strlen_nonascii_loop
    b .L_strlen_tail

    // First read the aligned blocks within the current page, masking out the
    // bytes before the pointer.
.L_strlen_page_cross:
    bic x1, x0, 15
    ldp x2, x3, [x1]
    lsl x4, x0, 3
    mov x7, -1
.if !{little_endian}

    lsr x4, x7, x4
.else

    lsl x4, x7, x4
.endif
    orr x4, x4, STRLEN_REP8_80
    orn x2, x2, x4
    orn x5, x3, x4
    tst x0, 8
    csel x2, x2, x7, eq
    csel x3, x3, x5, eq
    b .L_strlen_page_cross_entry

.size strlen, .-strlen
"#,
    little_endian = const cfg!(target_endian = "little") as u8,
);
