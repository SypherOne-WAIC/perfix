; SPDX-License-Identifier: GPL-3.0-or-later
; Copyright (C) 2026 SypherOne WAIC

; Переключение стека при запуске ELF-программы.
;
; Программа выполняется в ring 0, но со своим стеком. Перед переходом в
; точку входа сохраняются callee-saved регистры ядра, чтобы после возврата
; Rust-код не получил испорченное состояние.

BITS 32

section .text

global elf_enter
global elf_enter_user
global elf_enter_user_async
global elf_restore_kernel
global context_switch
global fork_child_restore

; void elf_enter(u32 entry, u32 stack_top)
elf_enter:
    mov eax, [esp + 4]      ; entry
    mov ecx, [esp + 8]      ; stack_top

    push ebp
    push ebx
    push esi
    push edi

    ; Вложенные запуски: сохраняем ESP на стек глубиной 8.
    mov edx, [elf_saved_depth]
    cmp edx, 15
    jae .no_nested
    mov [elf_saved_esp + edx * 4], esp
    inc edx
    mov [elf_saved_depth], edx

.no_nested:
    mov esp, ecx
    xor ebp, ebp
    cld

    mov dx, 0x10
    mov ds, dx
    mov es, dx
    mov fs, dx
    mov gs, dx

    ; На входе статической программы EDX — это rtld_fini. glibc
    ; регистрирует его как destructor через __cxa_atexit, поэтому
    ; мусор в EDX приводит к вызову случайного адреса при exit().
    ; Остальные регистры тоже обнуляем для чистого начального состояния.
    xor edx, edx
    xor ebx, ebx
    xor ecx, ecx
    xor esi, esi
    xor edi, edi

    jmp eax

; void elf_enter_user(u32 entry, u32 stack_top)
;
; Как и elf_enter, сохраняет контекст ядра, но затем строит кадр iret и
; переходит в ring 3. Селекторы: 0x1B — user code (RPL=3), 0x23 — user
; data (RPL=3). Прерывания в user mode пока запрещены (EFLAGS.IF=0):
; i386-ветка ещё не имеет обработчиков аппаратных IRQ.
elf_enter_user:
    mov eax, [esp + 4]      ; entry
    mov ecx, [esp + 8]      ; stack_top (уже с argc/argv)

    push ebp
    push ebx
    push esi
    push edi

    mov edx, [elf_saved_depth]
    cmp edx, 15
    jae .no_nested
    mov [elf_saved_esp + edx * 4], esp
    inc edx
    mov [elf_saved_depth], edx

.no_nested:
    ; Переключаемся на user-стек и кладём туда кадр iret:
    ; SS, ESP, EFLAGS, CS, EIP.
    mov esp, ecx

    mov dx, 0x23
    mov ds, dx
    mov es, dx
    mov fs, dx
    mov gs, dx
    cld

    push dword 0x23         ; user SS (RPL=3)
    push ecx                ; user ESP
    push dword 0x2          ; EFLAGS: IF=0, IOPL=0
    push dword 0x1B         ; user CS (RPL=3)
    push eax                ; EIP
    iret

; Возврат в ядро. Вызывается из обработчика int 0x80 (exit) и из
; обработчика исключений. Возвращается туда, откуда вызывали elf_enter
; или elf_enter_user.
elf_restore_kernel:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    cld

    mov edx, [elf_saved_depth]
    test edx, edx
    jz .no_saved
    dec edx
    mov [elf_saved_depth], edx
    mov esp, [elf_saved_esp + edx * 4]

.no_saved:
    pop edi
    pop esi
    pop ebx
    pop ebp
    ret

; void context_switch(u32 *old_esp, u32 new_esp)
;
; Сохраняет калибр-регистры и ESP текущего процесса в *old_esp, затем
; переключается на стек new_esp и восстанавливает регистры нового
; процесса. Адрес возврата уже лежит на его стеке.
context_switch:
    mov eax, [esp + 4]
    mov ecx, [esp + 8]

    push ebp
    push ebx
    push esi
    push edi

    mov [eax], esp
    mov esp, ecx

    pop edi
    pop esi
    pop ebx
    pop ebp
    ret

; void elf_enter_user_async(u32 entry, u32 stack_top)
;
; Вход в ring 3 для процесса, управляемого планировщиком: в отличие от
; elf_enter_user не сохраняет контекст ядра, потому что выход из такой
; программы происходит через планировщик, а не возвратом в run_loaded.
elf_enter_user_async:
    mov eax, [esp + 4]
    mov ecx, [esp + 8]

    mov esp, ecx

    mov dx, 0x23
    mov ds, dx
    mov es, dx
    mov fs, dx
    mov gs, dx
    cld

    push dword 0x23
    push ecx
    push dword 0x2
    push dword 0x1B
    push eax
    iret

; Возврат из fork в дочерний процесс.
;
; context_switch уже снял свои регистры и вернул управление сюда. На
; стеке лежит сохранённое состояние пользователя в порядке:
; EDI, ESI, EBP, EBX, EDX, ECX, затем кадр iret (EIP, CS, EFLAGS,
; user ESP, SS). EAX обнуляется: fork в ребёнке возвращает 0.
fork_child_restore:
    mov ax, 0x23
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    cld

    pop edi
    pop esi
    pop ebp
    pop ebx
    pop edx
    pop ecx
    pop eax
    mov gs, ax
    xor eax, eax
    iret

section .bss
align 4

elf_saved_esp:
    resd 16
elf_saved_depth:
    resd 1
