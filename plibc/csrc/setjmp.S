/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 */

/* plibc: setjmp/longjmp для i386 SysV ABI. */

    .text
    .globl setjmp
    .type setjmp, @function
setjmp:
    movl 4(%esp), %eax
    movl %ebx, 0(%eax)
    movl %esi, 4(%eax)
    movl %edi, 8(%eax)
    movl %ebp, 12(%eax)
    movl %esp, 16(%eax)
    movl (%esp), %edx
    movl %edx, 20(%eax)
    xorl %eax, %eax
    ret
    .size setjmp, .-setjmp

    .globl longjmp
    .type longjmp, @function
longjmp:
    movl 4(%esp), %eax
    movl 8(%esp), %edx
    movl 0(%eax), %ebx
    movl 4(%eax), %esi
    movl 8(%eax), %edi
    movl 12(%eax), %ebp
    movl 16(%eax), %ecx
    movl 20(%eax), %eax
    movl %ecx, %esp
    movl %eax, (%esp)
    testl %edx, %edx
    jne 1f
    movl $1, %edx
1:
    movl %edx, %eax
    ret
    .size longjmp, .-longjmp

    .section .note.GNU-stack,"",@progbits
