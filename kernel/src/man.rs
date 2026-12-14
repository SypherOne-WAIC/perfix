// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Короткие man-страницы для команд оболочки.
//!
//! Тексты встроены в ядро: на live-ISO и на только что установленной
//! системе `/usr/share/man` может отсутствовать, а справка нужна всегда.

/// Строка вида `имя — краткое описание` для `man` без аргумента.
pub const INDEX: &[u8] = b"\
Perfix manual: man <command>\n\
\n\
  ls cd pwd cat write rm mkdir rmdir cp mv\n\
  mount umount mkfs.ext4 listpart cdpart\n\
  install setup pfpak elev exec run\n\
  fetch date time timezone calc layout\n\
  reboot halt exit login help\n";

const PAGES: &[(&[u8], &[u8])] = &[
    (
        b"ls",
        b"ls [path]\n\
\n\
Lists files and directories. Without a path it lists the\n\
current directory. Directories are marked DIR, files FILE.\n",
    ),
    (
        b"cd",
        b"cd <path>\n\
\n\
Changes the current directory. Use '..' for the parent and\n\
'/' for the root of the selected volume.\n",
    ),
    (
        b"pwd",
        b"pwd\n\
\n\
Prints the current directory path.\n",
    ),
    (
        b"cat",
        b"cat <file>\n\
\n\
Prints a text file. Binary files are not recommended: use\n\
pview or the file manager for images.\n",
    ),
    (
        b"write",
        b"write <file> <text>\n\
\n\
Creates or overwrites a text file with <text>.\n",
    ),
    (
        b"rm",
        b"rm <path>\n\
\n\
Deletes a file. System files require 'elev rm ...' and a\n\
confirmation.\n",
    ),
    (
        b"mkdir",
        b"mkdir <path>\n\
\n\
Creates a directory (including missing parents).\n",
    ),
    (
        b"rmdir",
        b"rmdir <path>\n\
\n\
Removes an empty directory.\n",
    ),
    (
        b"cp",
        b"cp <source> <destination>\n\
\n\
Copies a file. The destination may be a directory.\n",
    ),
    (
        b"mv",
        b"mv <source> <destination>\n\
\n\
Moves or renames a file.\n",
    ),
    (
        b"mount",
        b"mount\n\
\n\
Shows filesystem information for the selected volume:\n\
type, block size and free space.\n",
    ),
    (
        b"umount",
        b"umount\n\
\n\
Flushes and unmounts the currently selected volume.\n",
    ),
    (
        b"mkfs.ext4",
        b"mkfs.ext4 <partition>\n\
\n\
Formats the partition as ext4. All data on the partition is\n\
lost. Requires 'elev mkfs.ext4 ...'.\n",
    ),
    (
        b"listpart",
        b"listpart\n\
\n\
Lists partitions on all disks: device, filesystem type,\n\
start LBA and size in sectors.\n",
    ),
    (
        b"cdpart",
        b"cdpart <a1|a2|...>\n\
\n\
Selects a partition as the current volume, for example a1\n\
or a2. Use listpart to see the names.\n",
    ),
    (
        b"install",
        b"install [partition] [format]\n\
\n\
Installs Perfix to an ext4 partition: kernel, GRUB and the\n\
first user account. 'install' without arguments shows the\n\
interactive installer.\n",
    ),
    (
        b"setup",
        b"setup [partition] [format]\n\
\n\
Alias of install.\n",
    ),
    (
        b"pfpak",
        b"pfpak <command>\n\
\n\
Package manager. Commands:\n\
  pfpak list             installed packages\n\
  pfpak info <name>      package details\n\
  pfpak search <text>    search repositories\n\
  elev pfpak install <name>\n\
  elev pfpak remove <name>\n\
  elev pfpak update      refresh INDEX cache\n\
  elev pfpak upgrade <name>|all\n\
  elev pfpak switch-release <release>\n\
  elev pfpak mvarch <arch>\n",
    ),
    (
        b"elev",
        b"elev <command>\n\
\n\
Runs one command with superuser rights. On an installed\n\
system a superuser password is requested.\n",
    ),
    (
        b"exec",
        b"exec <file>\n\
\n\
Runs a static ELF executable. In pdesk, GUI programs are\n\
started with 'run <file>' instead.\n",
    ),
    (
        b"run",
        b"run <file>\n\
\n\
Runs a GUI program (PDesk SDK) in the graphical shell.\n",
    ),
    (
        b"fetch",
        b"fetch\n\
\n\
Shows system information: Perfix version, CPU, memory,\n\
graphics mode and network status.\n",
    ),
    (
        b"date",
        b"date\n\
\n\
Prints the current date and time from the RTC.\n",
    ),
    (
        b"time",
        b"time [sync [host]]\n\
\n\
Prints or sets the clock. 'time sync' uses SNTP and the\n\
default pool; 'time sync <host>' uses the given server.\n",
    ),
    (
        b"timezone",
        b"timezone <GMT+N>\n\
\n\
Sets the time zone offset, for example GMT+3. The value is\n\
saved in /etc/timezone when possible.\n",
    ),
    (
        b"calc",
        b"calc\n\
\n\
Simple integer calculator, for example: calc 2 + 2.\n",
    ),
    (
        b"layout",
        b"layout\n\
\n\
Switches the keyboard layout (English/Russian) in the text\n\
console. In pdesk use Alt+Shift or right Ctrl.\n",
    ),
    (
        b"reboot",
        b"reboot\n\
\n\
Restarts the computer (ACPI/EFI reset, PS/2 reset and\n\
triple fault as fallbacks).\n",
    ),
    (
        b"halt",
        b"halt\n\
\n\
Turns the computer off (ACPI S5, legacy ports, EFI\n\
ResetSystem as fallbacks).\n",
    ),
    (
        b"exit",
        b"exit\n\
\n\
In the text console: logs out (or leaves the live session).\n\
In pterm: closes pdesk and returns to the console.\n",
    ),
    (
        b"login",
        b"login\n\
\n\
Shows the text login prompt on an installed system.\n",
    ),
    (
        b"help",
        b"help\n\
\n\
Shows the list of available shell commands.\n",
    ),
    (
        b"man",
        b"man [command]\n\
\n\
Shows a short manual page. Without an argument lists all\n\
available pages.\n",
    ),
];

/// Возвращает текст man-страницы команды.
pub fn page(name: &[u8]) -> Option<&'static [u8]> {
    PAGES
        .iter()
        .find(|(command, _)| *command == name)
        .map(|(_, text)| *text)
}

/// Сколько строк в тексте (для прокрутки экрана).
pub fn line_count(text: &[u8]) -> usize {
    if text.is_empty() {
        return 0;
    }

    let mut lines = 1usize;
    let mut start = 0usize;

    while start < text.len() {
        if let Some(offset) = text[start..].iter().position(|&byte| byte == b'\n') {
            lines += 1;
            start += offset + 1;
        } else {
            break;
        }
    }

    // Текст заканчивается переводом строки: не считаем пустую строку.
    if text.last() == Some(&b'\n') {
        lines = lines.saturating_sub(1);
    }

    lines
}
