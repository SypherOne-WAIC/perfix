; SPDX-License-Identifier: GPL-3.0-or-later
; Copyright (C) 2026 SypherOne WAIC

; Perfix amd64 boot entry
; Architecture: x86-64 (long mode)
; Boot protocol: Multiboot 2
;
; Multiboot 2 — 32-битный протокол: загрузчик передаёт управление в
; защищённом режиме с выключенной страничной адресацией. Поэтому здесь
; два этапа:
;   1. 32-битный код (_start) строит таблицы страниц, включает PAE и
;      long mode и делает дальний переход;
;   2. 64-битный код (long_mode_entry) вызывает ядро.
; Оба этапа живут в одном ELF64-образе: секция .multiboot идёт первой,
; чтобы заголовок попал в первый загружаемый сегмент.

BITS 32

MB2_MAGIC       equ 0xE85250D6
MB2_ARCH_I386   equ 0
PAGE_PRESENT    equ 1
PAGE_WRITABLE   equ 2
PAGE_LARGE      equ 0x80
EFER_LME        equ 1 << 8
CR0_PG          equ 1 << 31
CR4_PAE         equ 1 << 5

; Заполняет каталог страниц 512 записями по 2 МиБ.
; %1 — каталог, %2 — начальный физический адрес.
%macro fill_pd 2
    mov edi, %1
    mov eax, %2
    or eax, PAGE_PRESENT | PAGE_WRITABLE | PAGE_LARGE
    mov ecx, 512
%%next:
    mov [edi], eax
    add eax, 0x200000
    add edi, 8
    loop %%next
%endmacro

section .multiboot
align 8
mb2_header_start:
    dd MB2_MAGIC
    dd MB2_ARCH_I386
    dd mb2_header_end - mb2_header_start
    dd -(MB2_MAGIC + MB2_ARCH_I386 + (mb2_header_end - mb2_header_start))

    ; Тег framebuffer (тип 5): линейный режим 1024x768, 32 бита.
    ; GRUB может выбрать другой режим из gfxpayload, но без этого тега
    ; он оставит текстовый режим VGA.
    align 8
    dw 5
    dw 0
    dd 20
    dd 1024
    dd 768
    dd 32

    ; Завершающий тег.
    align 8
    dw 0
    dw 0
    dd 8

mb2_header_end:

section .bss
align 4096

; Таблицы страниц для тождественного отображения первых 4 ГиБ.
; PML4 -> PDPT -> 4 каталога по 512 записей по 2 МиБ.
pml4:
    resb 4096
pdpt:
    resb 4096
pd0:
    resb 4096
pd1:
    resb 4096
pd2:
    resb 4096
pd3:
    resb 4096

align 8
; Указатель на Multiboot 2 info, переданный загрузчиком в EBX.
mb2_info_ptr:
    resq 1

align 16
stack_bottom:
    ; pdesk рисует рабочий стол и держит крупные локальные буферы,
    ; поэтому стека нужно заметно больше, чем консольной оболочке.
    resb 524288
stack_top:

section .text
global _start
extern kernel_main

_start:
    cli
    cld

    ; GRUB: EAX = 0x36D76289, EBX = адрес Multiboot 2 info.
    mov [mb2_info_ptr], ebx

    mov esp, stack_top
    xor ebp, ebp

    ; Своя GDT: у GRUB нет 64-битного сегмента кода.
    lgdt [gdt64_pointer]

    ; Обнуляем таблицы страниц (на случай, если загрузчик не обнулил .bss).
    xor eax, eax
    mov edi, pml4
    mov ecx, (6 * 4096) / 4
    rep stosd

    ; PML4[0] -> PDPT
    mov edi, pml4
    mov eax, pdpt
    or eax, PAGE_PRESENT | PAGE_WRITABLE
    mov [edi], eax

    ; PDPT[0..3] -> каталоги pd0..pd3 (по 1 ГиБ каждый).
    mov edi, pdpt
    mov eax, pd0
    or eax, PAGE_PRESENT | PAGE_WRITABLE
    mov [edi], eax
    mov eax, pd1
    or eax, PAGE_PRESENT | PAGE_WRITABLE
    mov [edi + 8], eax
    mov eax, pd2
    or eax, PAGE_PRESENT | PAGE_WRITABLE
    mov [edi + 16], eax
    mov eax, pd3
    or eax, PAGE_PRESENT | PAGE_WRITABLE
    mov [edi + 24], eax

    ; Каждый каталог: 512 страниц по 2 МиБ, физический адрес = виртуальный.
    fill_pd pd0, 0x00000000
    fill_pd pd1, 0x40000000
    fill_pd pd2, 0x80000000
    fill_pd pd3, 0xC0000000

    ; PAE.
    mov eax, cr4
    or eax, CR4_PAE
    mov cr4, eax

    ; CR3 = PML4.
    mov eax, pml4
    mov cr3, eax

    ; EFER.LME = 1.
    mov ecx, 0xC0000080
    rdmsr
    or eax, EFER_LME
    wrmsr

    ; CR0.PG = 1: включаем long mode (совместимый режим пока 32-битный).
    mov eax, cr0
    or eax, CR0_PG
    mov cr0, eax

    ; Дальний переход на 64-битный сегмент кода.
    jmp dword 0x08:long_mode_entry

BITS 64
default rel

long_mode_entry:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax

    ; Обычные (не long) сегменты нужны для 64-битного стека.
    mov rsp, stack_top
    xor rbp, rbp

    ; SSE2 обязателен для amd64 ABI: C-часть pdesk (minimp3) возвращает
    ; float в XMM. Включаем FPU и OSFXSR/OSXMMEXCPT.
    mov rax, cr0
    and rax, ~(1 << 2)      ; CR0.EM = 0
    or rax, (1 << 1)        ; CR0.MP = 1
    mov cr0, rax
    mov rax, cr4
    or rax, (3 << 9)        ; OSFXSR | OSXMMEXCPT
    mov cr4, rax

    mov rdi, [mb2_info_ptr]
    call kernel_main

.hang:
    cli
    hlt
    jmp .hang

section .data
align 8

gdt64:
    dq 0
    ; 0x08: 64-битный сегмент кода, DPL=0, L=1.
    dq 0x00AF9A000000FFFF
    ; 0x10: сегмент данных.
    dq 0x00CF92000000FFFF
gdt64_end:

gdt64_pointer:
    dw gdt64_end - gdt64 - 1
    dq gdt64
