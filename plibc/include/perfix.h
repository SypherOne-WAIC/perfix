// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PERFIX_KERNEL_H
#define PERFIX_KERNEL_H

#ifdef __cplusplus
extern "C" {
#endif

/* Выполняет встроенную команду оболочки Perfix.
 * password может быть NULL; для elev при неверном пароле возвращает -EACCES.
 * Возвращает длину вывода или отрицательный errno; статус команды
 * записывается в *status (если status не NULL). */
int perfix_kernel_command(const char *command, const char *password,
                          char *output, int capacity, int *status);

#ifdef __cplusplus
}
#endif

#endif /* PERFIX_KERNEL_H */
