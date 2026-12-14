; SPDX-License-Identifier: GPL-3.0-or-later
; Copyright (C) 2026 SypherOne WAIC

; Переход в 64-битную ELF-программу и возврат в ядро.
;
; Программа выполняется в ring 0 со своим стеком, как и в 32-битном
; ядре. Перед переходом сохраняются callee-saved регистры ядра и RSP,
; чтобы после exit() вернуться в Rust-код.

BITS 64

section .bss
align 8
saved_rsp:
    resq 1

section .text

global elf64_enter
global elf64_exit

; void elf64_enter(u64 entry, u64 stack_top)
elf64_enter:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15

    mov [rel saved_rsp], rsp

    mov rax, rdi        ; точка входа
    mov rsp, rsi        ; стек программы
    and rsp, -16
    xor rbp, rbp

    ; Чистое начальное состояние, как у статической программы.
    xor rdi, rdi
    xor rsi, rsi
    xor rdx, rdx
    xor rcx, rcx
    xor r8, r8
    xor r9, r9
    xor r10, r10
    xor r11, r11

    call rax

; Возврат в ядро после exit() или возврата из _start.
elf64_exit:
    mov rsp, [rel saved_rsp]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
