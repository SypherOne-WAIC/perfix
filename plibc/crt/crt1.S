/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 */

/* plibc: заглушка crt1.o для TCC.
 *
 * TCC при статической компоновке всегда ищет crt1.o. Настоящая точка
 * входа `_start` находится в Rust-части libplibc (plibc/src/lib.rs) и
 * попадает в программу вместе с остальными функциями библиотеки. */

    .section .note.GNU-stack,"",@progbits
