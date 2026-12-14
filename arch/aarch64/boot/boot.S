/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 */

// Точка входа aarch64: QEMU virt передаёт DTB в x0.
.section .text.boot
.global _start

_start:
    // Заголовок Linux arm64 Image: QEMU загружает его по text_offset
    // и передаёт адрес DTB в x0.
    b .Lreal_start
    .long 0
    .quad 0x80000          // text_offset
    .quad 0                // image_size
    .quad 0                // flags
    .quad 0
    .quad 0
    .quad 0
    .ascii "ARM\x64"
    .long 0

.Lreal_start:
    // Разрешаем FP/SIMD на EL1/EL0: иначе компилятор ловит trap
    // на инструкциях NEON (EC=0x7).
    mrs x1, cpacr_el1
    orr x1, x1, #(0x3 << 20)
    msr cpacr_el1, x1
    isb

    // Очистка BSS.
    ldr x1, =__bss_start
    ldr x2, =__bss_end

1:
    cmp x1, x2
    b.hs 2f
    str xzr, [x1], #8
    b 1b

2:
    // Стек растёт вниз от __stack_top.
    ldr x1, =__stack_top
    mov sp, x1
    // x0 уже содержит адрес DTB — передаём его в kmain.
    bl kmain

3:
    wfe
    b 3b

// Вектора исключений: 16 записей по 0x80 байт.
.section .text
.align 11
.global exception_vectors

exception_vectors:
    .macro ventry handler, index
    .align 7
    mov x3, #\index
    b \handler
    .endm

    ventry exception_common, 0
    ventry exception_common, 1
    ventry exception_common, 2
    ventry exception_common, 3
    .align 7
    b sync_entry
    .align 7
    b irq_entry
    ventry exception_common, 6
    ventry exception_common, 7
    ventry exception_common, 8
    ventry exception_common, 9
    ventry exception_common, 10
    ventry exception_common, 11
    ventry exception_common, 12
    ventry exception_common, 13
    ventry exception_common, 14
    ventry exception_common, 15

// SVC/исключение из EL1: сохраняем регистры и вызываем Rust.
sync_entry:
    sub sp, sp, #256
    stp x0, x1, [sp, #0]
    stp x2, x3, [sp, #16]
    stp x4, x5, [sp, #32]
    stp x6, x7, [sp, #48]
    stp x8, x9, [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]
    stp x16, x17, [sp, #128]
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    str x30, [sp, #240]

    mrs x0, esr_el1
    mrs x1, elr_el1
    mov x2, sp
    bl sync_handler

    ldr x30, [sp, #240]
    ldp x28, x29, [sp, #224]
    ldp x26, x27, [sp, #208]
    ldp x24, x25, [sp, #192]
    ldp x22, x23, [sp, #176]
    ldp x20, x21, [sp, #160]
    ldp x18, x19, [sp, #144]
    ldp x16, x17, [sp, #128]
    ldp x14, x15, [sp, #112]
    ldp x12, x13, [sp, #96]
    ldp x10, x11, [sp, #80]
    ldp x8, x9, [sp, #64]
    ldp x6, x7, [sp, #48]
    ldp x4, x5, [sp, #32]
    ldp x2, x3, [sp, #16]
    ldp x0, x1, [sp, #0]
    add sp, sp, #256
    eret

// IRQ: сохраняем x0-x30, вызываем Rust-обработчик, возвращаемся через eret.
irq_entry:
    sub sp, sp, #768
    stp q0, q1, [sp, #256]
    stp q2, q3, [sp, #288]
    stp q4, q5, [sp, #320]
    stp q6, q7, [sp, #352]
    stp q8, q9, [sp, #384]
    stp q10, q11, [sp, #416]
    stp q12, q13, [sp, #448]
    stp q14, q15, [sp, #480]
    stp q16, q17, [sp, #512]
    stp q18, q19, [sp, #544]
    stp q20, q21, [sp, #576]
    stp q22, q23, [sp, #608]
    stp q24, q25, [sp, #640]
    stp q26, q27, [sp, #672]
    stp q28, q29, [sp, #704]
    stp q30, q31, [sp, #736]

    stp x0, x1, [sp, #0]
    stp x2, x3, [sp, #16]
    stp x4, x5, [sp, #32]
    stp x6, x7, [sp, #48]
    stp x8, x9, [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]
    stp x16, x17, [sp, #128]
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    str x30, [sp, #240]

    bl irq_handler

    ldp q30, q31, [sp, #736]
    ldp q28, q29, [sp, #704]
    ldp q26, q27, [sp, #672]
    ldp q24, q25, [sp, #640]
    ldp q22, q23, [sp, #608]
    ldp q20, q21, [sp, #576]
    ldp q18, q19, [sp, #544]
    ldp q16, q17, [sp, #512]
    ldp q14, q15, [sp, #480]
    ldp q12, q13, [sp, #448]
    ldp q10, q11, [sp, #416]
    ldp q8, q9, [sp, #384]
    ldp q6, q7, [sp, #352]
    ldp q4, q5, [sp, #320]
    ldp q2, q3, [sp, #288]
    ldp q0, q1, [sp, #256]

    ldr x30, [sp, #240]
    ldp x28, x29, [sp, #224]
    ldp x26, x27, [sp, #208]
    ldp x24, x25, [sp, #192]
    ldp x22, x23, [sp, #176]
    ldp x20, x21, [sp, #160]
    ldp x18, x19, [sp, #144]
    ldp x16, x17, [sp, #128]
    ldp x14, x15, [sp, #112]
    ldp x12, x13, [sp, #96]
    ldp x10, x11, [sp, #80]
    ldp x8, x9, [sp, #64]
    ldp x6, x7, [sp, #48]
    ldp x4, x5, [sp, #32]
    ldp x2, x3, [sp, #16]
    ldp x0, x1, [sp, #0]
    add sp, sp, #768
    eret

exception_common:
    mrs x0, esr_el1
    mrs x1, elr_el1
    mrs x2, far_el1
    bl exception_handler
5:
    wfe
    b 5b

// Запуск ELF-программы: x0 = entry, x1 = stack.
.section .text
.global exec_enter
exec_enter:
    sub sp, sp, #96
    stp x19, x20, [sp, #0]
    stp x21, x22, [sp, #16]
    stp x23, x24, [sp, #32]
    stp x25, x26, [sp, #48]
    stp x27, x28, [sp, #64]
    stp x29, x30, [sp, #80]
    ldr x2, =exec_kernel_sp
    mov x3, sp
    str x3, [x2]
    mov sp, x1
    br x0

.global exec_exit
exec_exit:
    ldr x2, =exec_kernel_sp
    ldr x3, [x2]
    mov sp, x3
    ldp x19, x20, [sp, #0]
    ldp x21, x22, [sp, #16]
    ldp x23, x24, [sp, #32]
    ldp x25, x26, [sp, #48]
    ldp x27, x28, [sp, #64]
    ldp x29, x30, [sp, #80]
    add sp, sp, #96
    ret

.section .bss
.align 8
exec_kernel_sp:
    .quad 0
