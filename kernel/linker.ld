/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 */

OUTPUT_FORMAT(elf32-i386)
ENTRY(_start)
SECTIONS
{
    . = 1M;
    .multiboot ALIGN(4) : { KEEP(*(.multiboot)) }
    .text ALIGN(4K) : { *(.text .text.*) }
    .rodata ALIGN(4K) : { *(.rodata .rodata.*) }
    .data ALIGN(4K) : { *(.data .data.*) }
    .bss ALIGN(4K) : { *(COMMON) *(.bss .bss.*) }
    kernel_end = .;
}
