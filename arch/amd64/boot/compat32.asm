; Вход в 32-битный режим совместимости и возврат в 64-битное ядро.
;
; Программа работает в ring 0 с 32-битным стеком и 32-битными адресами.
; Прерывания из compatibility mode приходят в 64-битные обработчики,
; поэтому выход устроен через `compat32_exit` из syscall-слоя.

BITS 64

section .bss
align 8
compat_saved_rsp:
    resq 1

section .text

global compat32_enter
global compat32_exit

; void compat32_enter(u32 entry, u32 stack_top)
compat32_enter:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15

    mov [rel compat_saved_rsp], rsp

    ; iretq-кадр: SS, ESP, RFLAGS, CS32, EIP.
    push qword 0x10             ; стек — 32-битный сегмент данных
    push rsi                    ; ESP (младшие 32 бита)
    push qword 0x2              ; RFLAGS: IF=0
    push qword 0x18             ; CS32
    push rdi                    ; EIP

    xor rax, rax
    xor rbx, rbx
    xor rcx, rcx
    xor rdx, rdx
    xor rsi, rsi
    xor rdi, rdi
    xor rbp, rbp

    iretq

; Возврат в ядро после exit() или исключения.
compat32_exit:
    mov rsp, [rel compat_saved_rsp]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
