// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Данные PfPak Store: repo.list → INDEX → MANIFEST.
//!
//! Модуль не рисует интерфейс: он загружает каталог пакетов через
//! [`Platform`] и складывает разобранные записи в массив [`Entry`].

use crate::locale::{tr, Text};
use crate::Platform;

/// Максимум пакетов в каталоге.
pub const MAX_ENTRIES: usize = 64;
/// Максимум категорий в панели.
pub const MAX_CATEGORIES: usize = 16;

/// Одна карточка каталога.
#[derive(Clone, Copy)]
pub struct Entry {
    pub name: [u8; 32],
    pub name_len: usize,
    pub version: [u8; 16],
    pub version_len: usize,
    pub description: [u8; 96],
    pub description_len: usize,
    pub category: [u8; 24],
    pub category_len: usize,
    pub architectures: [u8; 32],
    pub architectures_len: usize,
    pub kind: [u8; 16],
    pub kind_len: usize,
    pub installed: bool,
    pub size: u32,
}

impl Entry {
    pub const EMPTY: Self = Self {
        name: [0; 32],
        name_len: 0,
        version: [0; 16],
        version_len: 0,
        description: [0; 96],
        description_len: 0,
        category: [0; 24],
        category_len: 0,
        architectures: [0; 32],
        architectures_len: 0,
        kind: [0; 16],
        kind_len: 0,
        installed: false,
        size: 0,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }

    pub fn category(&self) -> &[u8] {
        &self.category[..self.category_len]
    }
}

/// Состояние загрузки каталога.
pub struct Store {
    pub entries: [Entry; MAX_ENTRIES],
    pub count: usize,
    pub categories: [[u8; 24]; MAX_CATEGORIES],
    pub category_lens: [usize; MAX_CATEGORIES],
    pub category_count: usize,
    /// Архитектура, под которую загружается каталог.
    pub arch: [u8; 8],
    pub arch_len: usize,
    pub loaded: bool,
    pub error: bool,
    pub status: [u8; 120],
    pub status_len: usize,
    // --- Состояние окна ---
    pub selected: usize,
    pub filter: u8,
    pub search: [u8; 32],
    pub search_len: usize,
    pub details: bool,
    pub category_filter: usize,
    pub install_status: [u8; 96],
    pub install_status_len: usize,
    pub install_error: bool,
}

impl Store {
    pub const fn new() -> Self {
        Self {
            entries: [Entry::EMPTY; MAX_ENTRIES],
            count: 0,
            categories: [[0; 24]; MAX_CATEGORIES],
            category_lens: [0; MAX_CATEGORIES],
            category_count: 0,
            arch: [0; 8],
            arch_len: 0,
            loaded: false,
            error: false,
            status: [0; 120],
            status_len: 0,
            selected: 0,
            filter: 0,
            search: [0; 32],
            search_len: 0,
            details: false,
            category_filter: usize::MAX,
            install_status: [0; 96],
            install_status_len: 0,
            install_error: false,
        }
    }

    fn set_status(&mut self, text: &[u8], error: bool) {
        self.error = error;
        self.status_len = text.len().min(self.status.len());
        self.status[..self.status_len].copy_from_slice(&text[..self.status_len]);
    }

    /// Загружает каталог пакетов из первого репозитория repo.list.
    pub fn load(&mut self, platform: &mut dyn Platform) {
        self.count = 0;
        self.category_count = 0;
        self.loaded = true;

        let mut repo = [0u8; 512];
        let mut path = [0u8; 256];
        let Ok(text) = platform.load_text_file(b"/etc/pfpak/repo.list", &mut repo, &mut path)
        else {
            self.set_status(tr(Text::StoreRepoMissing), true);
            return;
        };

        if text.length == 0 {
            self.set_status(tr(Text::StoreRepoEmpty), true);
            return;
        }

        // Поле 1 — URL, поле 2 — RELEASE:<имя>.
        let line = first_line(&repo[..text.length]);
        let Some(split) = line.iter().position(|&byte| byte == b' ' || byte == b'\t') else {
            self.set_status(tr(Text::StoreRepoBad), true);
            return;
        };
        let url = &line[..split];
        let release_field = trim(&line[split..]);
        let release = release_field
            .strip_prefix(b"RELEASE:")
            .unwrap_or(release_field);

        // Архитектура.
        let mut arch_file = [0u8; 16];
        let mut arch_path = [0u8; 64];
        let arch = match platform.load_text_file(b"/etc/pfpak/arch", &mut arch_file, &mut arch_path)
        {
            Ok(loaded) if loaded.length > 0 => trim(&arch_file[..loaded.length]),
            _ => default_arch(),
        };
        let arch = arch.split(|&byte| byte == b' ' || byte == b'\t' || byte == b'\n')
            .next()
            .unwrap_or(default_arch());
        self.arch_len = arch.len().min(self.arch.len());
        self.arch[..self.arch_len].copy_from_slice(&arch[..self.arch_len]);

        let Some((base_buffer, base_length)) = build_base(url, release, arch) else {
            self.set_status(tr(Text::StoreUrlLong), true);
            return;
        };
        let base = &base_buffer[..base_length];

        let mut index_url = [0u8; 512];
        let Some(index_len) = join(base, b"/INDEX", &mut index_url) else {
            self.set_status(tr(Text::StoreUrlLong), true);
            return;
        };

        let mut index = [0u8; 8192];
        let index_length = match platform.fetch_resource(
            &index_url[..index_len],
            &mut index,
            true,
        ) {
            Ok(length) => length,
            Err(error) => {
                let mut message = [0u8; 120];
                let mut length = 0usize;
                let _ = push(&mut message, &mut length, tr(Text::StoreIndexFailed));
                let _ = push(&mut message, &mut length, b": ");
                let error = if error.len() > 80 { &error[..80] } else { error };
                let _ = push(&mut message, &mut length, error);
                self.set_status(&message[..length], true);
                return;
            }
        };

        for line in index[..index_length].split(|&byte| byte == b'\n') {
            let line = trim(line);

            if line.is_empty() || line[0] == b'#' {
                continue;
            }

            let Some(split) = line.iter().position(|&byte| byte == b' ' || byte == b'\t') else {
                continue;
            };
            let name = &line[..split];
            let version = trim(&line[split..]);

            if name.is_empty() || self.count >= MAX_ENTRIES {
                continue;
            }

            let Some(entry) = self.load_manifest(platform, base, name, version) else {
                continue;
            };

            self.entries[self.count] = entry;
            self.count += 1;
        }

        self.collect_categories();

        if self.count == 0 {
            self.set_status(tr(Text::StoreCatalogEmpty), true);
        } else {
            self.set_status(tr(Text::StoreCatalogLoaded), false);
        }
    }

    fn load_manifest(
        &mut self,
        platform: &mut dyn Platform,
        base: &[u8],
        name: &[u8],
        version: &[u8],
    ) -> Option<Entry> {
        let mut manifest_url = [0u8; 512];
        let mut length = 0usize;
        push(&mut manifest_url, &mut length, base)?;
        push(&mut manifest_url, &mut length, b"/")?;
        push(&mut manifest_url, &mut length, name)?;
        push(&mut manifest_url, &mut length, b"/MANIFEST")?;

        let mut manifest = [0u8; 4096];
        let size = platform
            .fetch_resource(&manifest_url[..length], &mut manifest, true)
            .ok()?;

        let mut entry = Entry::EMPTY;
        copy_field(&mut entry.name, &mut entry.name_len, name);
        copy_field(&mut entry.version, &mut entry.version_len, version);

        for line in manifest[..size].split(|&byte| byte == b'\n') {
            let line = trim(line);
            let Some(colon) = line.iter().position(|&byte| byte == b':') else {
                continue;
            };
            let key = trim(&line[..colon]);
            let value = trim(&line[colon + 1..]);

            match key {
                b"name" => copy_field(&mut entry.name, &mut entry.name_len, value),
                b"version" => copy_field(&mut entry.version, &mut entry.version_len, value),
                b"description" => {
                    copy_field(&mut entry.description, &mut entry.description_len, value)
                }
                b"category" => copy_field(&mut entry.category, &mut entry.category_len, value),
                b"architectures" => copy_field(
                    &mut entry.architectures,
                    &mut entry.architectures_len,
                    value,
                ),
                b"type" => copy_field(&mut entry.kind, &mut entry.kind_len, value),
                b"size" => {
                    let mut size = 0u32;

                    for &byte in value {
                        if byte.is_ascii_digit() {
                            size = size.saturating_mul(10).saturating_add((byte - b'0') as u32);
                        }
                    }

                    entry.size = size;
                }
                _ => {}
            }
        }

        // Установлен ли пакет: наличие /etc/pfpak/InstalledPaks/<name>/MANIFEST.
        let mut installed_path = [0u8; 256];
        let mut installed_len = 0usize;
        push(&mut installed_path, &mut installed_len, b"/etc/pfpak/InstalledPaks/")?;
        push(&mut installed_path, &mut installed_len, name)?;
        push(&mut installed_path, &mut installed_len, b"/MANIFEST")?;

        let mut installed_text = [0u8; 8];
        let mut installed_full = [0u8; 256];
        entry.installed = platform
            .load_text_file(
                &installed_path[..installed_len],
                &mut installed_text,
                &mut installed_full,
            )
            .map(|loaded| loaded.existed)
            .unwrap_or(false);

        Some(entry)
    }

    fn collect_categories(&mut self) {
        self.category_count = 0;

        for index in 0..self.count {
            let category = self.entries[index].category();
            let category = if category.is_empty() { b"Other" as &[u8] } else { category };

            if self
                .categories[..self.category_count]
                .iter()
                .zip(self.category_lens[..self.category_count].iter())
                .any(|(slot, &len)| &slot[..len] == category)
            {
                continue;
            }

            if self.category_count >= MAX_CATEGORIES {
                return;
            }

            let slot = self.category_count;
            let length = category.len().min(self.categories[slot].len());
            self.categories[slot][..length].copy_from_slice(&category[..length]);
            self.category_lens[slot] = length;
            self.category_count += 1;
        }
    }
}

fn first_line(data: &[u8]) -> &[u8] {
    for line in data.split(|&byte| byte == b'\n') {
        let line = trim(line);

        if !line.is_empty() && line[0] != b'#' {
            return line;
        }
    }

    &[]
}

fn trim(mut data: &[u8]) -> &[u8] {
    while !data.is_empty() && matches!(data[0], b' ' | b'\t' | b'\r') {
        data = &data[1..];
    }

    while !data.is_empty() && matches!(data[data.len() - 1], b' ' | b'\t' | b'\r') {
        data = &data[..data.len() - 1];
    }

    data
}

fn copy_field(target: &mut [u8], length: &mut usize, value: &[u8]) {
    let count = value.len().min(target.len());
    target[..count].copy_from_slice(&value[..count]);
    *length = count;
}

fn push(out: &mut [u8], length: &mut usize, data: &[u8]) -> Option<()> {
    if *length + data.len() > out.len() {
        return None;
    }

    out[*length..*length + data.len()].copy_from_slice(data);
    *length += data.len();
    Some(())
}

fn join(base: &[u8], suffix: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut length = 0usize;
    push(out, &mut length, base)?;
    push(out, &mut length, suffix)?;
    Some(length)
}

/// Приводит GitHub-ссылку `/tree/<branch>/<path>` к raw-адресу.
///
/// pfpak делает то же самое, поэтому Store должен читать repo.list так же,
/// иначе `raw.githubusercontent.com/.../tree/main/pfpak/...` даёт 404.
fn normalize_url(url: &[u8]) -> [u8; 512] {
    let mut out = [0u8; 512];
    let mut length = 0usize;
    const PREFIX: &[u8] = b"https://raw.githubusercontent.com/";

    if !url.starts_with(PREFIX) {
        let count = url.len().min(out.len());
        out[..count].copy_from_slice(&url[..count]);
        return out;
    }

    let rest = &url[PREFIX.len()..];

    let Some(position) = find(rest, b"/tree/").or_else(|| find(rest, b"/blob/")) else {
        let count = url.len().min(out.len());
        out[..count].copy_from_slice(&url[..count]);
        return out;
    };

    // <prefix><owner>/<repo><rest[position..]> — оставляем `<owner>/<repo>/`
    // вместо `<owner>/<repo>/tree/<branch>/`.
    let _ = push(&mut out, &mut length, PREFIX);
    let _ = push(&mut out, &mut length, &rest[..position]);
    // `<owner>/<repo>/tree/<branch>/<path>` → `<owner>/<repo>/<branch>/<path>`.
    let after = &rest[position + b"/tree/".len()..];
    let _ = push(&mut out, &mut length, b"/");
    let _ = push(&mut out, &mut length, after);
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }

    (0..=haystack.len() - needle.len()).find(|&index| &haystack[index..index + needle.len()] == needle)
}

/// Базовый URL каталога: `<url>/(archupd/<arch>|fatcat)`.
fn build_base(url: &[u8], release: &[u8], arch: &[u8]) -> Option<([u8; 512], usize)> {
    let normalized = normalize_url(url);
    let normalized_end = normalized
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(normalized.len());
    let url = trim(&normalized[..normalized_end]);

    let mut out = [0u8; 512];
    let mut length = 0usize;
    push(&mut out, &mut length, url)?;

    if !release.is_empty() && release != b"fatcat" {
        push(&mut out, &mut length, b"/archupd/")?;
        push(&mut out, &mut length, arch)?;
    } else if !release.is_empty() {
        push(&mut out, &mut length, b"/")?;
        push(&mut out, &mut length, release)?;
    }

    Some((out, length))
}

#[cfg(target_arch = "x86_64")]
fn default_arch() -> &'static [u8] {
    b"amd64"
}

#[cfg(target_arch = "aarch64")]
fn default_arch() -> &'static [u8] {
    b"aarch64"
}

#[cfg(target_arch = "x86")]
fn default_arch() -> &'static [u8] {
    b"i386"
}


impl Store {
    fn matches(&self, index: usize) -> bool {
        let entry = &self.entries[index];

        if self.filter == 1 && !entry.installed {
            return false;
        }

        if self.category_filter != usize::MAX {
            let category = entry.category();
            let category = if category.is_empty() { b"Other" as &[u8] } else { category };
            let slot = self.category_filter;

            if slot >= self.category_count
                || &self.categories[slot][..self.category_lens[slot]] != category
            {
                return false;
            }
        }

        if self.search_len == 0 {
            return true;
        }

        contains_ignore_case(entry.name(), &self.search[..self.search_len])
            || contains_ignore_case(&entry.description[..], &self.search[..self.search_len])
    }

    fn filtered(&self) -> usize {
        (0..self.count).filter(|&index| self.matches(index)).count()
    }

    fn visible_entry(&self, visible_index: usize) -> Option<usize> {
        let mut current = 0usize;

        for index in 0..self.count {
            if self.matches(index) {
                if current == visible_index {
                    return Some(index);
                }

                current += 1;
            }
        }

        None
    }

    fn set_install_status(&mut self, text: &[u8], error: bool) {
        self.install_error = error;
        self.install_status_len = text.len().min(self.install_status.len());
        self.install_status[..self.install_status_len]
            .copy_from_slice(&text[..self.install_status_len]);
    }

    pub fn paint(&mut self, platform: &mut dyn crate::Platform, area: crate::window::Rect) {
        use crate::window::Rect;

        let white = 0x00ff_ffff;
        let dim = 0x0090_a0b0;
        let panel = 0x002c_5a7c;
        let selected_color = 0x002c_5a7c;

        platform.fill_rect(area.x, area.y, area.width, area.height, 0x0018_2028);

        if !self.loaded {
            self.load(platform);
        }

        if self.details {
            self.paint_details(platform, area, white, dim, panel);
            return;
        }

        // Поиск.
        platform.fill_rect(area.x + 8, area.y + 8, area.width - 16, 24, 0x0010_1820);
        platform.draw_rect(area.x + 8, area.y + 8, area.width - 16, 24, panel);
        platform.draw_text(area.x + 14, area.y + 12, tr(Text::StoreSearch), dim, 0x0010_1820);
        platform.draw_text(area.x + 78, area.y + 12, &self.search[..self.search_len], white, 0x0010_1820);

        // Фильтры.
        let filters: [&[u8]; 2] = [tr(Text::StoreAll), tr(Text::StoreInstalled)];
        let mut x = area.x + 10;

        for (index, label) in filters.iter().enumerate() {
            let width = 112;
            platform.fill_rect(
                x,
                area.y + 40,
                width,
                22,
                if self.filter as usize == index { panel } else { 0x0010_1820 },
            );
            platform.draw_text(x + 8, area.y + 43, label, white, 0x0010_1820);
            x += width + 4;
        }

        // Категории.
        let sidebar_width = 150;
        platform.draw_text(area.x + 10, area.y + 70, tr(Text::StoreCategories), dim, 0x0018_2028);
        let mut y = area.y + 90;

        for index in 0..self.category_count {
            let length = self.category_lens[index];
            let category = &self.categories[index][..length];
            let active = self.category_filter == index;
            platform.fill_rect(area.x + 6, y - 3, sidebar_width - 12, 20,
                if active { selected_color } else { 0x0018_2028 });
            platform.draw_text(area.x + 10, y, category, white, 0x0018_2028);
            y += 20;
        }

        if self.category_filter == usize::MAX {
            platform.draw_text(area.x + 10, area.y + 70, tr(Text::StoreCategoriesAll), dim, 0x0018_2028);
        }

        // Список.
        let list_x = area.x + sidebar_width + 6;
        let list_width = area.width - sidebar_width - 14;
        platform.draw_text(list_x, area.y + 70, tr(Text::StoreName), dim, 0x0018_2028);
        platform.draw_text(list_x + list_width - 110, area.y + 70, tr(Text::StoreCategory), dim, 0x0018_2028);

        let visible = self.filtered();
        if visible == 0 {
            platform.draw_text(list_x, area.y + 96, tr(Text::StoreNoPackages), dim, 0x0018_2028);
        }

        let rows = ((area.height - 170) / 20).max(1) as usize;
        let first = self.selected.saturating_sub(rows.saturating_sub(1));
        let mut row = 0usize;

        for index in 0..self.count {
            if !self.matches(index) {
                continue;
            }

            if row < first {
                row += 1;
                continue;
            }

            if row - first >= rows {
                break;
            }

            let entry = &self.entries[index];
            let y = area.y + 92 + (row - first) as i32 * 20;
            let highlighted = row == self.selected;
            platform.fill_rect(list_x, y - 2, list_width, 19,
                if highlighted { selected_color } else { 0x0018_2028 });

            let mut line = [b' '; 96];
            let mut length = 0usize;
            push(&mut line, &mut length, entry.name());
            push(&mut line, &mut length, b" ");
            push(&mut line, &mut length, &entry.version[..entry.version_len]);
            if entry.installed {
                push(&mut line, &mut length, b" *");
            }
            platform.draw_text(list_x + 4, y, &line[..length], white, 0x0018_2028);
            let category = if entry.category().is_empty() { tr(Text::StoreOther) } else { entry.category() };
            platform.draw_text(list_x + list_width - 110, y, category, dim, 0x0018_2028);
            row += 1;
        }

        // Статус.
        let status_y = area.y + area.height - 22;
        platform.fill_rect(area.x, status_y - 4, area.width, 26, 0x0010_1820);
        let text = if self.install_status_len > 0 {
            &self.install_status[..self.install_status_len]
        } else {
            &self.status[..self.status_len]
        };
        let color = if self.install_status_len > 0 && self.install_error { 0x00f0_7070 } else { white };
        platform.draw_text(area.x + 8, status_y, text, color, 0x0010_1820);
        platform.draw_text(area.x + 8, area.y + area.height - 46,
            tr(Text::StoreCatalogHint), dim, 0x0018_2028);

        let _ = Rect { x: 0, y: 0, width: 0, height: 0 };
    }

    fn paint_details(
        &mut self,
        platform: &mut dyn crate::Platform,
        area: crate::window::Rect,
        white: u32,
        dim: u32,
        panel: u32,
    ) {
        let Some(index) = self.visible_entry(self.selected) else {
            platform.draw_text(area.x + 12, area.y + 12, tr(Text::StoreNoSelected), dim, 0x0018_2028);
            return;
        };

        let entry = self.entries[index];
        platform.draw_text(area.x + 16, area.y + 14, entry.name(), white, 0x0018_2028);

        let mut y = area.y + 44;
        let mut line = [b' '; 96];

        let mut field = |label: &[u8], value: &[u8], y: i32| {
            platform.draw_text(area.x + 16, y, label, dim, 0x0018_2028);
            platform.draw_text(area.x + 150, y, value, white, 0x0018_2028);
        };

        field(tr(Text::StoreCategory), entry.category(), y);
        y += 22;
        field(tr(Text::StoreArchitectures), &entry.architectures[..entry.architectures_len], y);
        y += 22;
        field(tr(Text::StoreType), &entry.kind[..entry.kind_len], y);
        y += 22;

        let mut version = [0u8; 32];
        let mut version_len = 0usize;
        push(&mut version, &mut version_len, b"version ");
        push(&mut version, &mut version_len, &entry.version[..entry.version_len]);
        field(tr(Text::StorePackage), &version[..version_len], y);
        y += 22;

        field(tr(Text::StoreInstalledField), if entry.installed { tr(Text::StoreYes) } else { tr(Text::StoreNo) }, y);
        y += 30;

        platform.draw_text(area.x + 16, y, tr(Text::StoreDescription), dim, 0x0018_2028);
        y += 20;

        let description = &entry.description[..entry.description_len];
        let width = ((area.width - 32) / 8).max(1) as usize;
        let mut offset = 0usize;

        while offset < description.len() && y < area.y + area.height - 90 {
            let end = (offset + width).min(description.len());
            platform.draw_text(area.x + 16, y, &description[offset..end], white, 0x0018_2028);
            offset = end;
            y += 18;
        }

        // Кнопки.
        let button_y = area.y + area.height - 70;
        let install = if entry.installed { tr(Text::StoreRemove) as &[u8] } else { tr(Text::StoreInstall) };
        platform.fill_rect(area.x + 16, button_y, 120, 26, panel);
        platform.draw_text(area.x + 32, button_y + 5, install, white, panel);
        platform.fill_rect(area.x + 148, button_y, 100, 26, panel);
        platform.draw_text(area.x + 164, button_y + 5, tr(Text::StoreBack), white, panel);

        if self.install_status_len > 0 {
            let color = if self.install_error { 0x00f0_7070 } else { 0x0060_e080 };
            platform.draw_text(area.x + 16, button_y + 34,
                &self.install_status[..self.install_status_len], color, 0x0018_2028);
        } else {
            platform.draw_text(area.x + 16, button_y + 34,
                tr(Text::StoreDetailsHint), dim, 0x0018_2028);
        }

        let _ = &mut line;
    }

    /// Обрабатывает клик мышью в клиентской области окна.
    ///
    /// Возвращает true, если интерфейс изменился и нужна перерисовка.
    pub fn handle_click(
        &mut self,
        platform: &mut dyn crate::Platform,
        area: crate::window::Rect,
        x: i32,
        y: i32,
    ) -> bool {
        if self.details {
            let button_y = area.y + area.height - 70;

            if x >= area.x + 16 && x < area.x + 136
                && y >= button_y && y < button_y + 26
            {
                if let Some(index) = self.visible_entry(self.selected) {
                    let install = !self.entries[index].installed;
                    self.install(platform, install);
                }
                return true;
            }

            if x >= area.x + 148 && x < area.x + 248
                && y >= button_y && y < button_y + 26
            {
                self.details = false;
                self.install_status_len = 0;
                return true;
            }

            return false;
        }

        // Кнопки фильтров.
        let filter_y = area.y + 40;

        if y >= filter_y && y < filter_y + 22 {
            for index in 0..2 {
                let filter_x = area.x + 10 + index as i32 * 116;

                if x >= filter_x && x < filter_x + 112 {
                    self.filter = index as u8;
                    self.selected = 0;
                    return true;
                }
            }
        }

        // Категории в левой панели.
        if x >= area.x + 6 && x < area.x + 150 {
            let first_y = area.y + 90;

            if y >= first_y - 4 {
                let index = ((y - first_y + 4) / 20) as usize;

                if index < self.category_count {
                    if self.category_filter == index {
                        self.category_filter = usize::MAX;
                    } else {
                        self.category_filter = index;
                    }
                    self.selected = 0;
                    return true;
                }
            }

            // Клик по заголовку "Categories" сбрасывает фильтр категорий.
            if y >= area.y + 66 && y < area.y + 88 {
                self.category_filter = usize::MAX;
                self.selected = 0;
                return true;
            }
        }

        // Карточка пакета: открыть полноэкранные детали.
        let list_x = area.x + 156;

        if x >= list_x && x < area.x + area.width - 8 {
            let rows = ((area.height - 170) / 20).max(1) as usize;
            let first = self.selected.saturating_sub(rows.saturating_sub(1));
            let list_top = area.y + 90;

            if y >= list_top {
                let row = first + ((y - list_top) / 20) as usize;

                if let Some(index) = self.visible_entry(row) {
                    self.selected = row;
                    self.details = true;
                    self.install_status_len = 0;
                    let _ = index;
                    return true;
                }
            }
        }

        false
    }

    /// Возвращает true, если окно нужно перерисовать.
    pub fn handle_key(&mut self, platform: &mut dyn crate::Platform, key: crate::Key) -> bool {
        match key {
            crate::Key::Escape => {
                if self.details {
                    self.details = false;
                    true
                } else {
                    false
                }
            }
            crate::Key::Enter => {
                if !self.details {
                    if self.visible_entry(self.selected).is_some() {
                        self.details = true;
                        self.install_status_len = 0;
                    }
                }
                true
            }
            crate::Key::ArrowUp => {
                if self.selected > 0 {
                    self.selected -= 1;
                }
                true
            }
            crate::Key::ArrowDown => {
                if self.selected + 1 < self.filtered() {
                    self.selected += 1;
                }
                true
            }
            crate::Key::ArrowLeft => {
                self.filter = self.filter.saturating_sub(1);
                self.selected = 0;
                true
            }
            crate::Key::ArrowRight => {
                self.filter = (self.filter + 1).min(1);
                self.selected = 0;
                true
            }
            crate::Key::Backspace => {
                if self.search_len > 0 {
                    self.search_len -= 1;
                    self.selected = 0;
                }
                true
            }
            crate::Key::Char(byte) => {
                if self.details && (byte == b'i' || byte == b'r') {
                    self.install(platform, byte == b'i');
                    return true;
                }

                if !self.details && self.search_len < self.search.len() && byte >= 0x20 {
                    self.search[self.search_len] = byte;
                    self.search_len += 1;
                    self.selected = 0;
                }
                true
            }
            _ => false,
        }
    }

    fn install(&mut self, platform: &mut dyn crate::Platform, install: bool) {
        let Some(index) = self.visible_entry(self.selected) else {
            return;
        };

        let entry = self.entries[index];
        let mut command = [0u8; 96];
        let mut length = 0usize;
        let _ = push(&mut command, &mut length, if install { b"pfpak install " } else { b"pfpak remove " });
        let _ = push(&mut command, &mut length, entry.name());

        let mut output = [0u8; 256];
        let mut prompt = [0u8; 64];
        let result = platform.run_elevated_command(&command[..length], b"", &mut output, &mut prompt);
        let message = &output[..result.length];

        if result.length > 0 {
            self.set_install_status(message, !message.starts_with(tr(Text::StoreInstalled)) && !message.starts_with(b"Removed"));
        } else {
            self.set_install_status(tr(Text::StoreDone), false);
        }

        if !self.install_error {
            self.entries[index].installed = install;
        }
    }
}

fn contains_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return needle.is_empty();
    }

    for start in 0..=haystack.len() - needle.len() {
        if haystack[start..start + needle.len()]
            .iter()
            .zip(needle.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
        {
            return true;
        }
    }

    false
}
