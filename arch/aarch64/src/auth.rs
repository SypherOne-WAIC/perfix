// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Пользователи, пароли и права доступа на aarch64.
//!
//! Формат `/etc/users` совпадает с i386/amd64:
//! `<role>:<name>:<salt-hex>:<hash-hex>`, role = `u` (пользователь)
//! или `r` (root). Пароль хранится только как солёный хеш.
//!
//! Если файла нет (live-ISO или система без учётных записей), всё
//! работает как root без входа — как на x86.

/// Путь к файлу учётных записей.
const USERS_PATH: &[u8] = b"etc/users";
/// Максимальная длина имени пользователя.
pub const USERNAME_MAX: usize = 16;
/// Максимальная длина пароля.
pub const PASSWORD_MAX: usize = 64;
const MAX_ACCOUNTS: usize = 8;

#[derive(Clone, Copy)]
struct Account {
    name: [u8; USERNAME_MAX],
    name_len: usize,
    salt: u64,
    hash: u64,
    super_user: bool,
}

impl Account {
    const EMPTY: Self = Self {
        name: [0; USERNAME_MAX],
        name_len: 0,
        salt: 0,
        hash: 0,
        super_user: false,
    };

    fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

static mut ACCOUNTS: [Account; MAX_ACCOUNTS] = [Account::EMPTY; MAX_ACCOUNTS];
static mut ACCOUNT_COUNT: usize = 0;
static mut ACCOUNTS_PRESENT: bool = false;

static mut SESSION_NAME: [u8; USERNAME_MAX] = [0; USERNAME_MAX];
static mut SESSION_NAME_LEN: usize = 0;
static mut SESSION_HOME: [u8; 64] = [0; 64];
static mut SESSION_HOME_LEN: usize = 0;
static mut SESSION_SUPER: bool = false;
static mut ELEVATED: bool = false;
static mut SALT_COUNTER: u64 = 0;

/// Читает `/etc/users` с уже смонтированного ext4.
pub fn init() {
    unsafe {
        ACCOUNT_COUNT = 0;
        ACCOUNTS_PRESENT = false;
    }

    let mut buffer = [0u8; 1024];
    let length = crate::read_system_file(USERS_PATH, &mut buffer);

    // Не оставляем выбранным второй диск: установщик и оболочка
    // рассчитывают начать с первого.
    let _ = crate::blk_activate(0);

    let Some(length) = length else {
        return;
    };

    parse_accounts(&buffer[..length]);

    unsafe {
        ACCOUNTS_PRESENT = ACCOUNT_COUNT > 0;
    }
}

/// Нужен ли вход в систему.
pub fn login_required() -> bool {
    unsafe { ACCOUNTS_PRESENT }
}

/// Открыт ли сеанс.
pub fn logged_in() -> bool {
    unsafe { SESSION_NAME_LEN > 0 }
}

/// Проверяет логин/пароль и открывает сеанс.
pub fn authenticate(name: &[u8], password: &[u8]) -> bool {
    let Some(account) = find_user(name) else {
        return false;
    };

    if !verify(&account, password) {
        return false;
    }

    set_session(&account);
    true
}

/// Домашний каталог текущего пользователя.
pub fn home() -> &'static [u8] {
    unsafe { &SESSION_HOME[..SESSION_HOME_LEN] }
}

/// Имя текущего пользователя (`root`, если вход не выполнялся).
pub fn username() -> &'static [u8] {
    unsafe {
        if SESSION_NAME_LEN > 0 {
            &SESSION_NAME[..SESSION_NAME_LEN]
        } else {
            b"root"
        }
    }
}

/// Есть ли права суперпользователя.
pub fn is_elevated() -> bool {
    unsafe { ELEVATED || SESSION_SUPER || !ACCOUNTS_PRESENT }
}

/// Временное повышение прав (`elev`).
pub fn set_elevated(value: bool) {
    unsafe {
        ELEVATED = value;
    }
}

/// Проверяет пароль суперпользователя (для pterm).
pub fn authorize_password(password: &[u8]) -> bool {
    !login_required() || super_password_valid(password)
}

/// Можно ли писать по абсолютному пути.
pub fn can_write(path: &[u8]) -> bool {
    if is_elevated() {
        return true;
    }

    is_user_path(path)
}

/// Относится ли путь к системной части.
pub fn is_system_path(path: &[u8]) -> bool {
    !is_user_path(path)
}

fn is_user_path(path: &[u8]) -> bool {
    let home = home();

    if home.is_empty() {
        return false;
    }

    path.starts_with(home) || path.starts_with(b"/tmp")
}

fn find_user(name: &[u8]) -> Option<Account> {
    let count = unsafe { ACCOUNT_COUNT };

    for index in 0..count {
        let account = unsafe { ACCOUNTS[index] };

        if account.name() == name {
            return Some(account);
        }
    }

    None
}

fn super_password_valid(password: &[u8]) -> bool {
    let count = unsafe { ACCOUNT_COUNT };

    for index in 0..count {
        let account = unsafe { ACCOUNTS[index] };

        if account.super_user && verify(&account, password) {
            return true;
        }
    }

    false
}

fn verify(account: &Account, password: &[u8]) -> bool {
    if password.is_empty() {
        return false;
    }

    hash_password(account.salt, password) == account.hash
}

fn set_session(account: &Account) {
    let mut home = [0u8; 64];
    let mut home_len = 0usize;

    if account.super_user {
        home[0] = b'/';
        home_len = 1;
    } else {
        for &byte in b"/home/" {
            home[home_len] = byte;
            home_len += 1;
        }

        for &byte in account.name() {
            if home_len >= home.len() {
                break;
            }

            home[home_len] = byte;
            home_len += 1;
        }
    }

    unsafe {
        SESSION_NAME_LEN = account.name_len;
        SESSION_NAME[..account.name_len].copy_from_slice(account.name());
        SESSION_HOME_LEN = home_len;
        SESSION_HOME[..home_len].copy_from_slice(&home[..home_len]);
        SESSION_SUPER = account.super_user;
    }
}

/// Собирает `/etc/users` для установщика.
pub fn build_accounts(
    username: &[u8],
    password: &[u8],
    super_password: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    if !valid_username(username) || password.is_empty() || super_password.is_empty() {
        return None;
    }

    let mut length = 0usize;
    let user_salt = random_salt();
    let user_hash = hash_password(user_salt, password);
    push_account(out, &mut length, b'u', username, user_salt, user_hash)?;

    let super_salt = random_salt() ^ 0xA5A5_5A5A_1234_5678;
    let super_hash = hash_password(super_salt, super_password);
    push_account(out, &mut length, b'r', b"root", super_salt, super_hash)?;

    Some(length)
}

/// Допустимое имя пользователя.
pub fn valid_username(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= USERNAME_MAX
        && name
            .iter()
            .all(|&byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn push_account(
    out: &mut [u8],
    length: &mut usize,
    role: u8,
    name: &[u8],
    salt: u64,
    hash: u64,
) -> Option<()> {
    push_byte(out, length, role)?;
    push_byte(out, length, b':')?;
    for &byte in name {
        push_byte(out, length, byte)?;
    }
    push_byte(out, length, b':')?;
    push_hex(out, length, salt)?;
    push_byte(out, length, b':')?;
    push_hex(out, length, hash)?;
    push_byte(out, length, b'\n')
}

fn push_byte(out: &mut [u8], length: &mut usize, byte: u8) -> Option<()> {
    if *length >= out.len() {
        return None;
    }

    out[*length] = byte;
    *length += 1;
    Some(())
}

fn push_hex(out: &mut [u8], length: &mut usize, value: u64) -> Option<()> {
    for shift in (0..64).step_by(4).rev() {
        let digit = ((value >> shift) & 0xf) as u8;
        push_byte(out, length, if digit < 10 { b'0' + digit } else { b'a' + digit - 10 })?;
    }

    Some(())
}

fn parse_accounts(data: &[u8]) {
    for line in data.split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }

        let mut fields = line.split(|&byte| byte == b':');
        let Some(role) = fields.next() else { continue };
        let Some(name) = fields.next() else { continue };
        let Some(salt_hex) = fields.next() else { continue };
        let Some(hash_hex) = fields.next() else { continue };

        if !valid_username(name) {
            continue;
        }

        let (Some(salt), Some(hash)) = (parse_hex(salt_hex), parse_hex(hash_hex)) else {
            continue;
        };

        let count = unsafe { ACCOUNT_COUNT };
        if count >= MAX_ACCOUNTS {
            break;
        }

        let mut account = Account::EMPTY;
        account.name_len = name.len().min(USERNAME_MAX);
        account.name[..account.name_len].copy_from_slice(&name[..account.name_len]);
        account.salt = salt;
        account.hash = hash;
        account.super_user = role == b"r";

        unsafe {
            ACCOUNTS[count] = account;
            ACCOUNT_COUNT = count + 1;
        }
    }
}

fn parse_hex(input: &[u8]) -> Option<u64> {
    if input.len() != 16 {
        return None;
    }

    let mut value = 0u64;
    for &byte in input {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        value = (value << 4) | digit as u64;
    }

    Some(value)
}

/// Солёный хеш пароля (та же схема, что на i386/amd64).
fn hash_password(salt: u64, password: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ salt;

    for round in 0..64u64 {
        hash = mix(hash, round as u8);
        hash = mix(hash, salt as u8);

        for &byte in password {
            hash = mix(hash, byte);
        }

        hash ^= salt.rotate_left((round % 63) as u32);
    }

    hash
}

fn mix(mut hash: u64, byte: u8) -> u64 {
    hash ^= byte as u64;
    hash = hash.wrapping_mul(0x100_0000_01b3);
    hash ^ (hash >> 29)
}

fn random_salt() -> u64 {
    let counter = unsafe {
        SALT_COUNTER = SALT_COUNTER.wrapping_add(1);
        SALT_COUNTER
    };

    crate::timer::ticks()
        ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (crate::rtc_seconds().unwrap_or(0)) << 17
}
