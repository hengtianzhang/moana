OUTPUT_ARCH(aarch64)
ENTRY(_head)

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

    . = @LOAD_ADDRESS@;

    .head.text.entry : {
        KEEP(*(.head.text.entry))
    }
    ASSERT(
        _head == @LOAD_ADDRESS@ && _head == ADDR(.head.text.entry) && SIZEOF(.head.text.entry) != 0,
        "_head must start .head.text.entry at the loader load address"
    )

    .head.text : {
        KEEP(*(.head.text .head.text.*))
    }

    .text : {
        _stext = .;
        *(.trap.text .trap.text.*)
        *(.text .text.*)
        _etext = .;
    }

    .rodata : {
        _srodata = .;
        *(.rodata .rodata.*)
        _erodata = .;
    }

    .boot.packages ALIGN(8) : SUBALIGN(8) {
        __kernel_pkg_start = .;
        KEEP(*(.boot.pkg.kernel))
        __kernel_pkg_end = .;

        . = ALIGN(8);
        __app_pkg_start = .;
        KEEP(*(.boot.pkg.app))
        __app_pkg_end = .;
    }

    .data : {
        _sdata = .;
        *(.data .data.*)
        _edata = .;
    }

    .boot.pgtables (NOLOAD) : ALIGN(@PAGE_SIZE@) {
        boot_pgd = .;
        . += @PAGE_SIZE@;
        boot_pud = .;
        . += 3 * @PAGE_SIZE@;
        boot_pgtables_end = .;
    }

    .bss (NOLOAD) : ALIGN(64) {
        _sbss = .;
        *(.bss .bss.* .sbss .sbss.*)
        *(COMMON)
        . = ALIGN(64);
        _ebss = .;
    }

    _end = .;
}
