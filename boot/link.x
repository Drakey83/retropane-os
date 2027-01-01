/*
 * RetroPane bare-metal image layout (shared by boot/hello and boot/bench).
 *
 * Loaded at 0xA8008000, the address HaRET (the SD launcher) and QEMU both use:
 * 32 KiB into SDRAM, which on the X51v starts at 0xA8000000 (SDCS2, see
 * docs/hw/memory-map.md). HaRET leaves its boot tags at 0xA8000100. Reserved below:
 * the bring-up page table at 0xA8004000 (16 KiB). The image area runs to the
 * resident loader's home, 0xA8400000 (4,064 KiB, R208 since 2026-12-01: it
 * ended at the vector page, 0xA80F0000, 928 KiB), for each image's code,
 * data, zeroed RAM and stacks.
 * 0xA8400000-0xA8500000 (1 MiB) is the resident loader's home
 * (boot/loader/link.x, ADR-0012), 0xA8500000-0xA8510000 its run log and
 * 0xA8510000-0xA8511000 the trace ring (item 54), 0xA8511000-0xA8512000
 * the card log's state, 0xA8512000-0xA8513000 the board record (what the
 * loader found at its first start, quality audit C39) and
 * 0xA8520000-0xA8550000 the card log's stream past the run
 * log (rp_hal_x51v::cardsink); in the same MiB, which the top MiB maps
 * (rp-hal-pxa27x::mmu::HIGH_PHYS), the exception vectors at 0xA85F0000,
 * the KData page at 0xA85F1000 and the top MiB's second-level table at
 * 0xA85F2000 (rt::take_kdata_page, ADR-0010 rule 8), and the whole-D-cache
 * clean's 32 KiB at 0xA85F8000 (rp-hal-pxa27x::cpu::CLEAN_REGION, never
 * data); no image may use them.
 * The bring-up MMU maps everything 1:1, so virtual = physical.
 */
ENTRY(_start)

MEMORY
{
    SDRAM (rwx) : ORIGIN = 0xA8008000, LENGTH = 0xA8400000 - 0xA8008000
}

SECTIONS
{
    .text : {
        KEEP(*(.text.start))
        /* The busiest code, on pages of its own, for the processor's own
         * memory (ADR-0006): empty here, filled by an image that has a list
         * of it (shell/today/build.rs, fast-code.txt). */
        __fast_start = .; __fast_end = .;
        *(.text .text.*)
    } > SDRAM

    .rodata : ALIGN(4) { *(.rodata .rodata.*) } > SDRAM
    /* The build's id (lld's --build-id, an image that asks for one:
     * rp-today, os-slim F10): its run log names it first, so the PC
     * finds the ELF whose words its records need. */
    .note.gnu.build-id : ALIGN(4) {
        __rp_build_id = .;
        KEEP(*(.note.gnu.build-id))
        __rp_build_id_end = .;
    } > SDRAM
    /* (faulting instruction, fixup) pairs for rt::try_read / try_write. */
    .rp_fixup : ALIGN(4) {
        __rp_fixup_start = .;
        KEEP(*(.rp_fixup))
        __rp_fixup_end = .;
    } > SDRAM
    /* The constructors of a C or C++ program's global objects, run before
     * its main (rp-hal-cabi), and what it would run at its end. Empty in a
     * Rust image. */
    .init_array : ALIGN(4) {
        __preinit_array_start = .;
        KEEP(*(.preinit_array))
        __preinit_array_end = .;
        __init_array_start = .;
        KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
        KEEP(*(.init_array))
        __init_array_end = .;
        __fini_array_start = .;
        KEEP(*(SORT_BY_INIT_PRIORITY(.fini_array.*)))
        KEEP(*(.fini_array))
        __fini_array_end = .;
    } > SDRAM
    /* Where the OS's apps may read (its code and constants) ends: on a
     * page of its own in the image that runs them (`__own_pages`,
     * shell/today/build.rs; docs/design/app-processes.md). */
    .data   : ALIGN(DEFINED(__own_pages) ? 4096 : 4) {
        __data_start = .;
        *(.data .data.*)
    } > SDRAM

    /* Zeroed RAM and stacks: after the loaded bytes. Never loaded, so the
     * raw image ends at .data. */
    /* On a cache line (32 bytes): the most anything in it asks for (a
     * DMA buffer on whole lines, the BTUART's sends, M7a; a C program's
     * big static arrays ask 16). A smaller start left such a buffer off
     * its line (lld warned, 2026-12-11). */
    .bss ALIGN(32) (NOLOAD) : ALIGN(4) {
        __bss_start = .;
        *(.bss .bss.* COMMON)
        . = ALIGN(4);
        __bss_end = .;
    } > SDRAM

    .stack (NOLOAD) : ALIGN(8) {
        __stack_bottom = .;
        /* The SVC stack: 16 KiB unless the image sizes it
         * (--defsym=__stack_size=..., rp-today: 24 KiB). Every image
         * reports its deepest use on returning to the loader. */
        . += DEFINED(__stack_size) ? __stack_size : 16K;
        __stack_top = .;
        . += 1536;
        __irq_stack_top = .;
        . += 512;
        __exc_stack_top = .;
        /* Abort mode: its own stack when the image needs one (the kernel
         * resolves page faults in abort mode; its build.rs passes
         * --defsym=__abt_stack_size=...). By default 0: shared with the
         * undefined-instruction stack, which only reports and stops. */
        . += DEFINED(__abt_stack_size) ? __abt_stack_size : 0;
        __abt_stack_top = .;
    } > SDRAM

    /* The run log's words (rp_log!, os-slim F10): in the ELF for the PC,
     * never loaded. A record names its words by their place here. */
    .rplog 0 (INFO) : { *(.rplog .rplog.*) }

    /DISCARD/ : { *(.ARM.exidx .ARM.exidx.* .ARM.extab.*) }
}
