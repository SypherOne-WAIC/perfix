// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Список репозиториев pfpak.
//!
//! Формат `/etc/pfpak/repo.list`:
//!
//! ```text
//! # комментарий
//! https://example.com/perfix/pfpak RELEASE:fatcat
//! ```
//!
//! Первое поле — базовый URL, второе — релиз (каталог внутри репозитория).
//! Метаданные пакета лежат по пути
//! `<url>/<release>/<package>/MANIFEST`, а архив —
//! `<url>/<release>/<package>/<package>-<version>.tar.gz`.
//!
//! Ссылки GitHub вида
//! `https://raw.githubusercontent.com/<owner>/<repo>/tree/<branch>/<path>`
//! автоматически приводятся к raw-адресу без `/tree/`.

const MAX_REPOS: usize = 8;
const URL_MAX: usize = 256;
const RELEASE_MAX: usize = 64;
const ARCH_MAX: usize = 8;

/// Файл с выбранной архитектурой для релизов нового образца.
pub const ARCH_PATH: &[u8] = b"/etc/pfpak/arch";
/// Архитектура по умолчанию: текущие сборки Perfix — i686.
#[cfg(target_arch = "x86_64")]
pub const DEFAULT_ARCH: &[u8] = b"amd64";
#[cfg(not(target_arch = "x86_64"))]
pub const DEFAULT_ARCH: &[u8] = b"i386";

#[derive(Clone, Copy)]
pub struct Repo {
    url: [u8; URL_MAX],
    url_len: usize,
    release: [u8; RELEASE_MAX],
    release_len: usize,
    arch: [u8; ARCH_MAX],
    arch_len: usize,
}

impl Repo {
    pub const EMPTY: Self = Self {
        url: [0; URL_MAX],
        url_len: 0,
        release: [0; RELEASE_MAX],
        release_len: 0,
        arch: [0; ARCH_MAX],
        arch_len: 0,
    };
}

/// Разбирает содержимое `repo.list`.
pub fn parse(data: &[u8], arch: &[u8], repos: &mut [Repo; MAX_REPOS]) -> usize {
    let mut count = 0usize;
    let mut position = 0usize;
    let arch = canonical_arch(arch).unwrap_or(DEFAULT_ARCH);

    for repo in repos.iter_mut() {
        *repo = Repo::EMPTY;
    }

    while position < data.len() && count < MAX_REPOS {
        let end = data[position..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|offset| position + offset)
            .unwrap_or(data.len());
        let mut line = trim(&data[position..end]);
        position = end + 1;

        if line.is_empty() || line[0] == b'#' {
            continue;
        }

        let split = line
            .iter()
            .position(|&byte| byte == b' ' || byte == b'\t')
            .unwrap_or(line.len());
        let url = &line[..split];
        line = trim(&line[split..]);

        let has_scheme = starts_with_ignore_case(url, b"http://")
            || starts_with_ignore_case(url, b"https://");

        if !has_scheme {
            continue;
        }

        // GitHub отдаёт веб-адрес вида
        // https://raw.githubusercontent.com/<owner>/<repo>/tree/<branch>/<path>.
        // Для загрузки нужен адрес без `/tree`: <owner>/<repo>/<branch>/<path>.
        let mut normalized = [0u8; URL_MAX];
        let Some(url) = normalize_url(url, &mut normalized) else {
            continue;
        };

        // Второе поле имеет вид `RELEASE:<name>`. Для совместимости со
        // старыми записями принимаем и просто имя релиза без префикса.
        let release = strip_release_prefix(line);

        if release.len() > RELEASE_MAX || !valid_release(release) {
            continue;
        }

        repos[count].url[..url.len()].copy_from_slice(url);
        repos[count].url_len = url.len();
        repos[count].release[..release.len()].copy_from_slice(release);
        repos[count].release_len = release.len();
        repos[count].arch[..arch.len()].copy_from_slice(arch);
        repos[count].arch_len = arch.len();
        count += 1;
    }

    count
}

/// Приводит веб-ссылки GitHub к адресам raw-хоста.
///
/// Поддерживается только `raw.githubusercontent.com/<owner>/<repo>/tree/`
/// (и `/blob/`) с непустыми ветвью и путём. Остальные URL копируются как
/// есть: pfpak не выполняет редиректы и не разбирает HTML-страницы.
fn normalize_url<'a>(url: &'a [u8], out: &'a mut [u8; URL_MAX]) -> Option<&'a [u8]> {
    const RAW_PREFIX: &[u8] = b"https://raw.githubusercontent.com/";

    if url.len() > URL_MAX {
        return None;
    }

    if starts_with_ignore_case(url, RAW_PREFIX) {
        let rest = &url[RAW_PREFIX.len()..];
        let tree = find(rest, b"/tree/").or_else(|| find(rest, b"/blob/"));

        if let Some(position) = tree {
            let before = &url[..RAW_PREFIX.len() + position];
            let after = &url[RAW_PREFIX.len() + position + b"/tree/".len()..];

            // В `rest` должны быть owner и repo, а после — ветвь и путь.
            if find(&rest[..position], b"/").is_some()
                && !after.is_empty()
                && after[0] != b'/'
                && after[after.len() - 1] != b'/'
                && find(after, b"/").is_some()
            {
                let length = before.len() + 1 + after.len();

                if length <= URL_MAX {
                    out[..before.len()].copy_from_slice(before);
                    out[before.len()] = b'/';
                    out[before.len() + 1..length].copy_from_slice(after);
                    return Some(&out[..length]);
                }
            }

            return None;
        }
    }

    out[..url.len()].copy_from_slice(url);
    Some(&out[..url.len()])
}

fn find(data: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || data.len() < needle.len() {
        return None;
    }

    data.windows(needle.len())
        .position(|window| window == needle)
}

/// Строит URL файла пакета.
pub fn build_url(
    repo: &Repo,
    package: &[u8],
    file: &[u8],
    out: &mut [u8; 512],
) -> Option<usize> {
    let mut length = 0usize;

    push(out, &mut length, &repo.url[..repo.url_len])?;
    push_release_path(repo, out, &mut length)?;
    push_separator(out, &mut length)?;
    push(out, &mut length, package)?;
    push_separator(out, &mut length)?;
    push(out, &mut length, file)?;

    Some(length)
}

/// Строит URL служебного файла репозитория (`INDEX`).
pub fn build_index_url(repo: &Repo, out: &mut [u8; 512]) -> Option<usize> {
    let mut length = 0usize;

    push(out, &mut length, &repo.url[..repo.url_len])?;
    push_release_path(repo, out, &mut length)?;
    push_separator(out, &mut length)?;
    push(out, &mut length, b"INDEX")?;
    Some(length)
}

/// Добавляет каталог релиза.
///
/// `fatcat` (и пустой релиз) сохраняет старую раскладку: пакеты лежат
/// прямо в каталоге релиза. Любой другой релиз использует дерево
/// архитектур: `archupd/<arch>/`. Так `switch-release archupd` вместе с
/// `mvarch amd64` переключает pfpak на пакеты для x86_64.
fn push_release_path(repo: &Repo, out: &mut [u8; 512], length: &mut usize) -> Option<()> {
    if repo.release_len == 0 {
        return Some(());
    }

    push_separator(out, length)?;

    if is_legacy_release(&repo.release[..repo.release_len]) {
        push(out, length, &repo.release[..repo.release_len])?;
    } else {
        push(out, length, b"archupd")?;
        push_separator(out, length)?;
        push(out, length, &repo.arch[..repo.arch_len])?;
    }

    Some(())
}

fn push_separator(out: &mut [u8; 512], length: &mut usize) -> Option<()> {
    if *length > 0 && out[*length - 1] != b'/' {
        if *length >= out.len() {
            return None;
        }

        out[*length] = b'/';
        *length += 1;
    }

    Some(())
}

fn push(out: &mut [u8; 512], length: &mut usize, data: &[u8]) -> Option<()> {
    if *length + data.len() > out.len() {
        return None;
    }

    out[*length..*length + data.len()].copy_from_slice(data);
    *length += data.len();
    Some(())
}

/// Допустимо ли имя релиза (без пробелов и служебных символов).
pub fn valid_release(release: &[u8]) -> bool {
    release.iter().all(|&byte| {
        byte > b' '
            && byte != b'#'
            && byte != b'?'
            && byte != b'\\'
            && !(byte == b'.' && release == b"..")
    })
}

/// Старый релиз `fatcat`: пакеты лежат прямо в его каталоге.
pub fn is_legacy_release(release: &[u8]) -> bool {
    release.eq_ignore_ascii_case(b"fatcat")
}

/// Приводит название архитектуры к каноническому виду.
pub fn canonical_arch(arch: &[u8]) -> Option<&'static [u8]> {
    let arch = trim(arch);

    if arch.eq_ignore_ascii_case(b"amd64") {
        Some(b"amd64")
    } else if arch.eq_ignore_ascii_case(b"i386") {
        Some(b"i386")
    } else if arch.eq_ignore_ascii_case(b"aarch64") {
        Some(b"aarch64")
    } else {
        None
    }
}

/// Разбирает `/etc/pfpak/arch`; неизвестное значение даёт `i386`.
pub fn parse_arch(data: &[u8]) -> &[u8] {
    canonical_arch(data).unwrap_or(DEFAULT_ARCH)
}

/// Переписывает поле релиза во всех записях `repo.list`.
///
/// Возвращает длину результата и число изменённых репозиториев.
pub fn rewrite_release(
    data: &[u8],
    out: &mut [u8],
    release: &[u8],
) -> Result<(usize, usize), &'static [u8]> {
    if !valid_release(release) {
        return Err(b"invalid release name");
    }

    rewrite_lines(data, out, |_url, _old, out, length| {
        append(out, length, b" RELEASE:") && append(out, length, release)
    }, true)
}

/// Заменяет только релизы `fatcat` (например, на `archupd`).
///
/// Записи с другим релизом копируются без изменений.
pub fn rewrite_legacy_release(
    data: &[u8],
    out: &mut [u8],
    release: &[u8],
) -> Result<(usize, usize), &'static [u8]> {
    if !valid_release(release) {
        return Err(b"invalid release name");
    }

    rewrite_lines(data, out, |_url, old, out, length| {
        if !is_legacy_release(old) {
            return true;
        }

        append(out, length, b" RELEASE:") && append(out, length, release)
    }, false)
}

/// Общий обход строк `repo.list` с заменой второго поля.
///
/// `rewrite_suffix` получает URL и старый релиз и дописывает новое поле.
/// При `all = false` строки с не-`fatcat` релизом копируются как есть.
fn rewrite_lines<F>(
    data: &[u8],
    out: &mut [u8],
    mut rewrite_suffix: F,
    all: bool,
) -> Result<(usize, usize), &'static [u8]>
where
    F: FnMut(&[u8], &[u8], &mut [u8], &mut usize) -> bool,
{
    let mut position = 0usize;
    let mut length = 0usize;
    let mut changed = 0usize;

    while position < data.len() {
        let end = data[position..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|offset| position + offset)
            .unwrap_or(data.len());
        let line = &data[position..end];
        let has_newline = end < data.len();

        if let Some((url, release)) = repo_line_parts(line) {
            let replace = all || is_legacy_release(release);

            if replace {
                if !append(out, &mut length, url)
                    || !rewrite_suffix(url, release, out, &mut length)
                    || !append(out, &mut length, b"\n")
                {
                    return Err(b"repo.list is too large");
                }
                changed += 1;
            } else {
                if !append_line(out, &mut length, line, has_newline) {
                    return Err(b"repo.list is too large");
                }
            }
        } else if !append_line(out, &mut length, line, has_newline) {
            return Err(b"repo.list is too large");
        }

        position = if has_newline { end + 1 } else { end };
    }

    Ok((length, changed))
}

fn append_line(out: &mut [u8], length: &mut usize, line: &[u8], newline: bool) -> bool {
    append(out, length, line) && (!newline || append(out, length, b"\n"))
}

fn append(out: &mut [u8], length: &mut usize, data: &[u8]) -> bool {
    if *length + data.len() > out.len() {
        return false;
    }

    out[*length..*length + data.len()].copy_from_slice(data);
    *length += data.len();
    true
}

/// Разбирает строку `repo.list` на URL и имя релиза.
fn repo_line_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let line = trim(line);

    if line.is_empty() || line[0] == b'#' {
        return None;
    }

    let split = line
        .iter()
        .position(|&byte| byte == b' ' || byte == b'\t')
        .unwrap_or(line.len());
    let url = &line[..split];

    if !starts_with_ignore_case(url, b"http://")
        && !starts_with_ignore_case(url, b"https://")
    {
        return None;
    }

    let release = trim(&line[split..]);
    let release = strip_release_prefix(release);
    Some((url, trim(release)))
}

/// Убирает необязательный префикс `RELEASE:` без учёта регистра.
pub fn strip_release_prefix(data: &[u8]) -> &[u8] {
    const PREFIX: &[u8] = b"RELEASE:";

    if data.len() >= PREFIX.len() && data[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) {
        &data[PREFIX.len()..]
    } else {
        data
    }
}

/// Начинается ли строка с префикса без учёта регистра.
fn starts_with_ignore_case(data: &[u8], prefix: &[u8]) -> bool {
    data.len() >= prefix.len() && data[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn trim(mut data: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = data.split_first() {
        if first == b' ' || first == b'\t' || first == b'\r' || first == b'\n' {
            data = rest;
        } else {
            break;
        }
    }

    while let Some((&last, rest)) = data.split_last() {
        if last == b' ' || last == b'\t' || last == b'\r' || last == b'\n' {
            data = rest;
        } else {
            break;
        }
    }

    data
}
