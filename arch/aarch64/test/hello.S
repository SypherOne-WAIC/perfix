/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 */

// Тест: openat/read/close через SVC и вывод файла /hello.txt.
.section .text
.global _start

_start:
    // openat(AT_FDCWD, "/hello.txt", O_RDONLY, 0)
    mov x0, #-100
    adr x1, path
    mov x2, #0
    mov x3, #0
    mov x8, #56
    svc #0
    mov x19, x0
    cmp x19, #0
    b.lt failed

    // read(fd, buffer, 128)
    mov x0, x19
    adr x1, buffer
    mov x2, #128
    mov x8, #63
    svc #0
    mov x20, x0
    cmp x20, #0
    b.le failed

    // write(1, buffer, n)
    mov x0, #1
    adr x1, buffer
    mov x2, x20
    mov x8, #64
    svc #0

    // close(fd)
    mov x0, x19
    mov x8, #57
    svc #0
    b exit

failed:
    mov x0, #1
    adr x1, error
    mov x2, #error_end - error
    mov x8, #64
    svc #0

exit:
    mov x0, #0
    mov x8, #93
    svc #0

path:
    .asciz "/hello.txt"
error:
    .ascii "open/read failed!\n"
error_end:

.section .bss
.align 4
buffer:
    .skip 128
