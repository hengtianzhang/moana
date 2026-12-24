// __arm_sc_memset - fill memory with a constant byte
//
// Copyright (c) 2012-2026, Arm Limited. SPDX-License-Identifier: MIT
//
// Source: https://github.com/ARM-software/optimized-routines/blob/414526d7a12976a70f882082ed25d8c8752fea35/string/aarch64/memset-scalar.S

core::arch::global_asm!(
    r#"
.section .text.moa_mem_memset, "ax", %progbits
.p2align 4
.global memset
.type memset, %function
memset:
    // x0 is the destination address, w1 is the fill value, x2 is the byte count. Copy the low eight
    // bits to the entire machine word.

    and w1, w1, 255
    orr w1, w1, w1, lsl 8
    orr w1, w1, w1, lsl 16

    cmp x2, 16
    b.lo .L_memset_set_lt16

    orr x1, x1, x1, lsl 32

    add x4, x0, x2
    cmp x2, 64
    b.hi .L_memset_set_gt64

    mov x3, 48
    and x3, x3, x2, lsr 1
    sub x5, x4, x3

    stp x1, x1, [x0]
    add x3, x0, x3
    stp x1, x1, [x3]
    stp x1, x1, [x5, -16]
    stp x1, x1, [x4, -16]
    ret

    .p2align 4
    // Cover both ends of a short range with overlapping stores that stay within bounds.
.L_memset_set_lt16:
    add x4, x0, x2
    cmp x2, 4
    b.lo 1f

    lsr x3, x2, 3
    sub x5, x4, x3, lsl 2
    str w1, [x0]
    str w1, [x0, x3, lsl 2]
    str w1, [x5, -4]
    str w1, [x4, -4]
    ret

1:
    cbz x2, 2f
    lsr x3, x2, 1
    strb w1, [x0]
    strb w1, [x0, x3]
    strb w1, [x4, -1]
2:
    ret

    .p2align 4
    // For 65 to 128 bytes, cover the first and last 64 bytes.
.L_memset_set_gt64:
    bic x3, x0, 15
    cmp x2, 128
    b.hi .L_memset_set_gt128

    stp x1, x1, [x0]
    stp x1, x1, [x0, 16]
    stp x1, x1, [x0, 32]
    stp x1, x1, [x0, 48]
    stp x1, x1, [x4, -64]
    stp x1, x1, [x4, -48]
    stp x1, x1, [x4, -32]
    stp x1, x1, [x4, -16]
    ret

    .p2align 4
    // Long zero fills can use 64-byte DC ZVA operations with ordinary stores at both ends.
.L_memset_set_gt128:

    stp x1, x1, [x0]
    stp x1, x1, [x3, 16]

    cmp x2, 256
    b.lo .L_memset_no_zva
    cbnz w1, .L_memset_no_zva
    mrs x5, dczid_el0
    and x5, x5, 31
    cmp x5, 4
    b.ne .L_memset_no_zva

    stp x1, x1, [x3, 32]
    stp x1, x1, [x3, 48]

    bic x3, x0, 63

    sub x2, x4, x3
    sub x2, x2, 128 + 1 + 64

    stp x1, x1, [x4, -64]
    stp x1, x1, [x4, -48]
    stp x1, x1, [x4, -32]
    stp x1, x1, [x4, -16]

    .p2align 4
.L_memset_zva64_loop:
    add x6, x3, 64
    add x3, x3, 128
    dc zva, x6
    dc zva, x3
    subs x2, x2, 128
    b.hs .L_memset_zva64_loop

    tbz x2, 6, .L_memset_done
    add x3, x3, 64
    dc zva, x3

.L_memset_done:
    ret

    .p2align 3
    // The ordinary long path writes 64 bytes per iteration and covers the tail from the end.
.L_memset_no_zva:

    sub x2, x4, x3
    sub x2, x2, 64 + 32

.L_memset_no_zva_loop:

    stp x1, x1, [x3, 32]
    stp x1, x1, [x3, 48]
    stp x1, x1, [x3, 64]
    stp x1, x1, [x3, 80]
    add x3, x3, 64
    subs x2, x2, 64
    b.hi .L_memset_no_zva_loop

    stp x1, x1, [x4, -64]
    stp x1, x1, [x4, -48]
    stp x1, x1, [x4, -32]
    stp x1, x1, [x4, -16]
    ret
.size memset, .-memset
"#,
    options(raw),
);
