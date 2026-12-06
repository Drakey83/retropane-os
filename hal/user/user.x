/*
 * RetroPane user process image layout (ADR-0009, ADR-0016): linked at the
 * PE base the loader prefers, one section per page-aligned group so each
 * page gets its section's rights (W^X), and turned into a PE file by
 * `cargo xtask` (relocations from --emit-relocs, so the kernel can load it
 * at any base).
 *
 *   0x10000           headers (the PE file's own; nothing here)
 *   0x11000  .text    code (read + execute)
 *   next page .rdata  constants (read)
 *   next page .data   data, then .bss (read + write; .bss reads as zero)
 *
 * A program linked with `--defsym=__rp_image_base=...` is laid out from
 * that base instead (headers there, code a page on): the port runner at
 * Game Mode's large region, so its modules reach it with a plain branch
 * (os-build.md O4c-6).
 */
ENTRY(_start)

SECTIONS
{
    . = DEFINED(__rp_image_base) ? __rp_image_base + 0x1000 : 0x00011000;
    .text : {
        KEEP(*(.text._start))
        *(.text .text.*)
    }

    . = ALIGN(4096);
    .rdata : {
        *(.rodata .rodata.*)
        /* C constructors (picolibc's __libc_init_array walks them): the
         * port runner's C library; read only, like the PE's own. */
        . = ALIGN(4);
        __preinit_array_start = .;
        KEEP(*(.preinit_array))
        __preinit_array_end = .;
        __init_array_start = .;
        KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
        KEEP(*(.init_array))
        __init_array_end = .;
    }

    . = ALIGN(4096);
    .data : {
        *(.data .data.*)
        . = ALIGN(4);
        __bss_start = .;
        *(.bss .bss.* COMMON)
        __bss_end = .;
    }

    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment) }
}
