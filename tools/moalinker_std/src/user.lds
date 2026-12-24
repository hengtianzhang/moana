OUTPUT_ARCH(aarch64)
ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    tls PT_TLS FLAGS(4);
    stack PT_GNU_STACK FLAGS(6);
}

SECTIONS
{
    . = @USER_LINK_BASE@;
    .text : {
        __text_start = .;
        KEEP(*(.text.entry))
        *(.text .text.*)
        __text_end = .;
    } :text

    . = ALIGN(@PAGE_SIZE@);
    .rodata : {
        __rodata_start = .;
        *(.rodata .rodata.*)
        *(.data.rel.ro .data.rel.ro.*)
        *(.got .got.*)
        __rodata_end = .;
    } :rodata

    .init_array ALIGN(8) : {
        __init_array_start = .;
        KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
        KEEP(*(.init_array))
        __init_array_end = .;
    } :rodata

    .fini_array ALIGN(8) : {
        __fini_array_start = .;
        KEEP(*(SORT_BY_INIT_PRIORITY(.fini_array.*)))
        KEEP(*(.fini_array))
        __fini_array_end = .;
    } :rodata

    . = ALIGN(MAX(16, MAX(ALIGNOF(.tdata), ALIGNOF(.tbss))));
    .tdata : {
        __tdata_start = .;
        *(.tdata .tdata.*)
        __tdata_end = .;
    } :rodata :tls
    .tbss : {
        __tbss_start = .;
        *(.tbss .tbss.*)
        __tbss_end = .;
    } :tls
    __tls_align = MAX(16, MAX(ALIGNOF(.tdata), ALIGNOF(.tbss)));
    __tls_mem_size = ABSOLUTE(__tbss_end - __tdata_start);

    . = ALIGN(@PAGE_SIZE@);
    .data : {
        __data_start = .;
        *(.data .data.*)
        __data_end = .;
    } :data
    .bss (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    } :data

    /* Reject dynamically linked inputs without adding them to a loadable segment. */
    .dynamic : {
        __dynamic_start = .;
        *(.dynamic)
        __dynamic_end = .;
    } :NONE
    .interp : {
        __interp_start = .;
        *(.interp)
        __interp_end = .;
    } :NONE
    ASSERT(SIZEOF(.dynamic) == 0, "dynamic linking is not supported")
    ASSERT(SIZEOF(.interp) == 0, "ELF interpreters are not supported")

    . = @USER_STACK_TOP@ - @ROOT_TASK_STACK_SIZE@;
    .stack ALIGN(@PAGE_SIZE@) (NOLOAD) : {
        . += @ROOT_TASK_STACK_SIZE@;
    } :stack

    /DISCARD/ : {
        *(.eh_frame .eh_frame_hdr)
        *(.comment .note .note.* .ARM.attributes)
    }
}
