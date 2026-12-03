OUTPUT_ARCH(aarch64)
ENTRY(_head)
EXTERN(__resume)

PHDRS
{
    init_text PT_LOAD FLAGS(5);
    init_rodata PT_LOAD FLAGS(4);
    init_data PT_LOAD FLAGS(6);
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
}

SECTIONS
{
    /DISCARD/ : {
        *(.eh_frame .eh_frame_hdr)
        *(.comment)
        *(.note .note.*)
        *(.interp .dynamic)
        *(.dynsym .dynstr .hash .gnu.hash)
        *(.gnu.version*)
        *(.rela*)
        *(.got .got.*)
        *(.got.plt)
        *(.plt .plt.* .iplt)
        *(.igot .igot.plt)
        *(.fixup)
        *(.gnu.warning)
        *(.ARM.attributes)
    }

    . = @KERNEL_LINK_BASE@;

    __kernel_start = .;

    __init_start = .;
    .init.text.entry : {
        KEEP(*(.head.text.entry))
        . = __kernel_start + @KERNEL_RESUME_FIELD@;
        QUAD(__resume - __kernel_start)
    } :init_text
    ASSERT(
        _head == __kernel_start && _head == ADDR(.init.text.entry) && SIZEOF(.init.text.entry) != 0,
        "_head must start the kernel .init.text.entry section"
    )
    .init.text : {
        *(.head.text .head.text.*)
        *(.init.text .init.text.*)
    } :init_text
    /* 启动时以 2 MiB 块映射整个内核映像，各 .init.* 节按输入节的要求对齐。 */
    .init.rodata : {
        *(.init.rodata .init.rodata.*)
    } :init_rodata
    .init.data : {
        *(.init.data .init.data.*)
    } :init_data
    .init.bss (NOLOAD) : {
        *(.init.bss .init.bss.*)
    } :init_data
    . = ALIGN(@PAGE_SIZE@);
    __init_end = .;

    /* 异常向量表位于常驻代码首个 4 KiB 页的起点。 */
    .text : {
        __text_start = .;
        KEEP(*(.trap.head))
        *(.trap.text .trap.text.*)
        *(.text .text.*)
        __text_end = .;
    } :text
    ASSERT(__resume >= __text_start && __resume < __text_end && (__resume % 4) == 0,
           "PSCI resume entry must be in resident text")
    .rodata : {
        __rodata_start = .;
        *(.rodata .rodata.*)
        __rodata_end = .;
    } :rodata
    .data : {
        __data_start = .;
        *(.data .data.*)
        __data_end = .;
    } :data
    .stack (NOLOAD) : ALIGN(16) {
        __stack_bottom = .;
        . += @KERNEL_STACK_SIZE@;
        __stack_top = .;
    } :data
    .bss (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    } :data

    __kernel_end = ALIGN(@PAGE_SIZE@);
    ASSERT(__kernel_end >= __kernel_start, "kernel image wraps the virtual address space")
}
