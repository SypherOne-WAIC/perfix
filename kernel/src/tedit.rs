// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Полноэкранный текстовый редактор `tedit` в духе GNU nano.
//!
//! Редактор использует всю консоль (240x67 в framebuffer-режиме):
//! строка заголовка, область текста, строка состояния и подсказка по
//! клавишам. Текст хранится в статическом буфере CP866 и при сохранении
//! конвертируется в UTF-8.

use crate::exfat::{self, FsError};
use crate::keyboard::{self, Key};
use crate::vga;

/// Максимальный размер редактируемого текста.
///
/// 64 КиБ достаточно для полного текста GNU GPL v3.0 (около 35 КБ).
const MAX_TEXT: usize = 65536;
/// UTF-8 представление не может быть длиннее двух байт на символ CP866.
const MAX_UTF8: usize = MAX_TEXT * 2;

const TITLE_ROW: usize = 0;
const TEXT_TOP: usize = 1;

const MAX_WIDTH: usize = vga::MAX_WIDTH;
const CUT_CAPACITY: usize = 256;

fn width() -> usize {
    vga::width()
}

fn text_rows() -> usize {
    vga::height().saturating_sub(3)
}

fn status_row() -> usize {
    vga::height().saturating_sub(2)
}

fn help_row() -> usize {
    vga::height() - 1
}

/// Буфер редактируемого текста.
struct Buffer {
    data: [u8; MAX_TEXT],
    len: usize,
}

impl Buffer {
    const fn new() -> Buffer {
        Buffer {
            data: [0; MAX_TEXT],
            len: 0,
        }
    }

    fn insert(&mut self, at: usize, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }

        if self.len + bytes.len() > self.data.len() {
            return false;
        }

        let at = at.min(self.len);
        let extra = bytes.len();

        let mut index = self.len;
        while index > at {
            self.data[index + extra - 1] = self.data[index - 1];
            index -= 1;
        }

        self.data[at..at + extra].copy_from_slice(bytes);
        self.len += extra;

        true
    }

    fn delete(&mut self, at: usize, count: usize) {
        let at = at.min(self.len);
        let count = count.min(self.len - at);

        if count == 0 {
            return;
        }

        let mut index = at;
        while index + count < self.len {
            self.data[index] = self.data[index + count];
            index += 1;
        }

        self.len -= count;
    }
}

static mut BUFFER: Buffer = Buffer::new();
static mut UTF8: [u8; MAX_UTF8] = [0; MAX_UTF8];

/// Глубина истории отмены.
const UNDO_ENTRIES: usize = 64;
/// Максимальный объём данных одного шага.
const UNDO_DATA: usize = 256;
const UNDO_INSERT: u8 = 1;
const UNDO_DELETE: u8 = 2;
const UNDO_REPLACE: u8 = 3;
/// Максимальная длина строки поиска/замены.
const QUERY_CAPACITY: usize = 128;

#[derive(Clone, Copy)]
struct UndoEntry {
    kind: u8,
    pos: usize,
    old_len: usize,
    new_len: usize,
    cursor_before: usize,
    cursor_after: usize,
    group: u32,
    data: [u8; UNDO_DATA],
}

impl UndoEntry {
    const fn empty() -> Self {
        Self {
            kind: 0,
            pos: 0,
            old_len: 0,
            new_len: 0,
            cursor_before: 0,
            cursor_after: 0,
            group: 0,
            data: [0; UNDO_DATA],
        }
    }
}

struct UndoState {
    entries: [UndoEntry; UNDO_ENTRIES],
    head: usize,
    count: usize,
    applied: usize,
    next_group: u32,
    merge: bool,
}

impl UndoState {
    const fn new() -> Self {
        Self {
            entries: [UndoEntry::empty(); UNDO_ENTRIES],
            head: 0,
            count: 0,
            applied: 0,
            next_group: 1,
            merge: false,
        }
    }

    fn reset(&mut self) {
        self.head = 0;
        self.count = 0;
        self.applied = 0;
        self.next_group = 1;
        self.merge = false;
    }

    fn at(&self, logical: usize) -> usize {
        (self.head + logical) % UNDO_ENTRIES
    }

    fn push(&mut self, mut entry: UndoEntry, mergeable: bool) {
        if self.applied < self.count {
            self.count = self.applied;
        }

        let slot = if self.count < UNDO_ENTRIES {
            let slot = self.at(self.count);
            self.count += 1;
            slot
        } else {
            let slot = self.head;
            self.head = (self.head + 1) % UNDO_ENTRIES;
            slot
        };

        if entry.group == 0 {
            entry.group = self.next_group;
            self.next_group = self.next_group.wrapping_add(1).max(1);
        }

        self.entries[slot] = entry;
        self.applied = self.count;
        self.merge = mergeable;
    }
}

static mut UNDO: UndoState = UndoState::new();

fn undo_state() -> &'static mut UndoState {
    unsafe { &mut *core::ptr::addr_of_mut!(UNDO) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Edit,
    ConfirmExit,
    Search,
    ReplaceSearch,
    ReplaceWith,
    ReplaceConfirm,
}

struct Editor<'a> {
    name: &'a [u8],
    cursor: usize,
    top_offset: usize,
    dirty: bool,
    saved: bool,
    new_file: bool,
    truncated: bool,
    mode: Mode,
    status: [u8; MAX_WIDTH],
    status_len: usize,
    cut: [u8; CUT_CAPACITY],
    cut_len: usize,
    find: [u8; QUERY_CAPACITY],
    find_len: usize,
    replace: [u8; QUERY_CAPACITY],
    replace_len: usize,
    prompt: [u8; QUERY_CAPACITY],
    prompt_len: usize,
    match_pos: usize,
    replaced: usize,
}

impl<'a> Editor<'a> {
    fn new(name: &'a [u8]) -> Editor<'a> {
        Editor {
            name,
            cursor: 0,
            top_offset: 0,
            dirty: false,
            saved: false,
            new_file: false,
            truncated: false,
            mode: Mode::Edit,
            status: [b' '; MAX_WIDTH],
            status_len: 0,
            cut: [0; CUT_CAPACITY],
            cut_len: 0,
            find: [0; QUERY_CAPACITY],
            find_len: 0,
            replace: [0; QUERY_CAPACITY],
            replace_len: 0,
            prompt: [0; QUERY_CAPACITY],
            prompt_len: 0,
            match_pos: 0,
            replaced: 0,
        }
    }

    fn set_status(&mut self, text: &[u8]) {
        let len = text.len().min(width());
        self.status[..len].copy_from_slice(&text[..len]);
        self.status_len = len;
    }

    fn clear_status(&mut self) {
        self.status_len = 0;
    }
}

/// Результат работы редактора.
pub struct Outcome {
    pub saved: bool,
}

fn load_ext4_file(
    path: &[u8],
    output: &mut [u8],
) -> Result<(usize, bool), FsError> {
    use crate::fs::ext4::{AtaDevice, Ext4};

    let device = AtaDevice::selected();
    let ext4 = Ext4::mount(
        &device,
        crate::disk::selected_lba(),
        crate::disk::selected_sectors(),
    )
    .map_err(|_| FsError::BadGeometry)?;

    let mut inode_number = 2u32;

    for component in path.split(|&byte| byte == b'/') {
        if component.is_empty() || component == b"." {
            continue;
        }

        inode_number = ext4
            .find_directory_entry(inode_number, component)
            .map_err(|_| FsError::BadGeometry)?
            .ok_or(FsError::PathNotFound)?;
    }

    let inode = ext4
        .read_inode(inode_number)
        .map_err(|_| FsError::BadGeometry)?;

    if inode.is_directory || inode.mode & 0xF000 != 0x8000 {
        return Err(FsError::NotAFile);
    }

    let utf8 = unsafe { &mut *core::ptr::addr_of_mut!(UTF8) };
    let mut offset = 0u64;

    while offset < inode.size && (offset as usize) < utf8.len() {
        let count = ext4
            .read_file(
                inode_number,
                offset,
                &mut utf8[offset as usize..],
            )
            .map_err(|_| FsError::BadGeometry)?;

        if count == 0 {
            break;
        }

        offset += count as u64;
    }

    let mut decoder = crate::utf8::Decoder::new();
    let mut decoded = [0u8; 4];
    let mut output_len = 0usize;

    for &byte in &utf8[..offset as usize] {
        let count = decoder.feed(
            byte,
            &mut decoded,
            crate::fs::exfat::fs::utf16_to_cp866,
        );

        if output_len + count > output.len() {
            break;
        }

        output[output_len..output_len + count]
            .copy_from_slice(&decoded[..count]);

        output_len += count;
    }

    let truncated = offset < inode.size || output_len == output.len();

    Ok((output_len, truncated))
}

/// Загружает текст файла с выбранного тома.
///
/// Отсутствующий файл возвращается как `FsError::PathNotFound`.
pub fn load_text(path: &[u8], output: &mut [u8]) -> Result<(usize, bool), FsError> {
    match crate::disk::selected_kind() {
        crate::disk::FsKind::Exfat => exfat::load_text_file(path, output),
        crate::disk::FsKind::Ext4 => load_ext4_file(path, output),
        crate::disk::FsKind::Other => Err(FsError::NotExfat),
    }
}

/// Загружает файл для GUI-редактора.
///
/// Возвращает `(длина, существовал, обрезан, длина пути)`, а в `resolved`
/// пишет абсолютный путь, по которому файл можно сохранить позже.
pub fn gui_load(
    name: &[u8],
    output: &mut [u8],
    resolved: &mut [u8],
) -> Result<(usize, bool, bool, usize), &'static [u8]> {
    let mut path = [0u8; 512];
    let Some(path_len) = crate::shell::resolve_path(name, &mut path) else {
        return Err(b"path is too long");
    };

    let copy = path_len.min(resolved.len());
    resolved[..copy].copy_from_slice(&path[..copy]);

    if path[..path_len].starts_with(b"/dsk/") {
        let mut location_path = [0u8; 512];
        let location = crate::shell::parse_file_location(
            &path[..path_len],
            &mut location_path,
        )?;

        return match load_location_text(&location, output) {
            Ok((length, truncated)) => Ok((length, true, truncated, copy)),
            Err(message) if message == b"path not found" => {
                Ok((0, false, false, copy))
            }
            Err(message) => Err(message),
        };
    }

    if crate::shell::reserved_path(&path[..path_len]) {
        return Err(b"reserved path");
    }

    match load_text(&path[..path_len], output) {
        Ok((length, truncated)) => Ok((length, true, truncated, copy)),
        Err(FsError::PathNotFound) => Ok((0, false, false, copy)),
        Err(error) => Err(error.message()),
    }
}

/// Загружает текст с любого раздела через общий слой файловых операций.
fn load_location_text(
    location: &crate::fs::FileLocation,
    output: &mut [u8],
) -> Result<(usize, bool), &'static [u8]> {
    let utf8 = unsafe { &mut *core::ptr::addr_of_mut!(UTF8) };
    let size = crate::fs::file_size(location)
        .map_err(|error| error.message())?;

    if size > utf8.len() as u64 {
        return Err(b"file is too large");
    }

    let count = crate::fs::read_file(location, utf8)
        .map_err(|error| error.message())?;
    let mut decoder = crate::utf8::Decoder::new();
    let mut decoded = [0u8; 4];
    let mut output_len = 0usize;

    for &byte in &utf8[..count] {
        let decoded_len = decoder.feed(
            byte,
            &mut decoded,
            crate::fs::exfat::fs::utf16_to_cp866,
        );

        if output_len + decoded_len > output.len() {
            return Ok((output_len, true));
        }

        output[output_len..output_len + decoded_len]
            .copy_from_slice(&decoded[..decoded_len]);
        output_len += decoded_len;
    }

    Ok((output_len, false))
}
/// Запускает редактор для файла `path`.
///
/// Отсутствующий файл считается новым. Возвращает ошибку только если
/// том или файл нельзя прочитать.
pub fn run(name: &[u8]) -> Result<Outcome, FsError> {
    if name.is_empty() {
        return Err(FsError::InvalidName);
    }

    let buffer = unsafe { &mut *core::ptr::addr_of_mut!(BUFFER) };
    buffer.len = 0;
    undo_state().reset();

    let mut editor = Editor::new(name);

    let is_exfat = matches!(
        crate::disk::selected_kind(),
        crate::disk::FsKind::Exfat
    );
    let is_ext4 = matches!(
        crate::disk::selected_kind(),
        crate::disk::FsKind::Ext4
    );

    let loaded = load_text(name, &mut buffer.data);

    match loaded {
        Ok((len, truncated)) => {
            buffer.len = len;
            editor.truncated = truncated;
        }
        Err(FsError::PathNotFound) if is_exfat || is_ext4 => {
            editor.new_file = true;
        }
        Err(error) => return Err(error),
    }

    if editor.truncated {
        editor.set_status(b"File truncated to 65536 bytes");
    }

    let mut needs_render = true;

    loop {
        ensure_visible(&buffer.data[..buffer.len], &mut editor);

        if needs_render {
            render(buffer, &mut editor);
            needs_render = false;
        }

        let key = keyboard::read_key();

        if editor.mode == Mode::ConfirmExit {
            match key {
                Key::Character(b'y') | Key::Character(b'Y') => {
                    if save(buffer, &mut editor) {
                        return Ok(Outcome { saved: true });
                    }

                    editor.mode = Mode::Edit;
                    needs_render = true;
                }
                Key::Character(b'n') | Key::Character(b'N') => {
                    return Ok(Outcome {
                        saved: editor.saved,
                    });
                }
                Key::Escape | Key::Control(b'c') => {
                    editor.mode = Mode::Edit;
                    editor.clear_status();
                    needs_render = true;
                }
                Key::None => pause(),
                _ => {}
            }

            continue;
        }

        if matches!(
            editor.mode,
            Mode::Search | Mode::ReplaceSearch | Mode::ReplaceWith | Mode::ReplaceConfirm
        ) {
            handle_find_key(buffer, &mut editor, key);
            needs_render = true;
            continue;
        }

        match key {
            Key::None => pause(),

            Key::Character(ch) => {
                editor.clear_status();
                insert_bytes(buffer, &mut editor, &[ch], true);
                needs_render = true;
            }

            Key::Enter => {
                editor.clear_status();
                insert_bytes(buffer, &mut editor, b"\n", false);
                needs_render = true;
            }

            Key::Tab => {
                editor.clear_status();
                insert_bytes(buffer, &mut editor, b"    ", false);
                needs_render = true;
            }

            Key::Backspace => {
                editor.clear_status();
                delete_before(buffer, &mut editor);
                needs_render = true;
            }

            Key::Delete => {
                editor.clear_status();
                delete_at(buffer, &mut editor);
                needs_render = true;
            }

            Key::ArrowLeft => {
                editor.clear_status();
                if editor.cursor > 0 {
                    editor.cursor -= 1;
                }
                needs_render = true;
            }

            Key::ArrowRight => {
                editor.clear_status();
                if editor.cursor < buffer.len {
                    editor.cursor += 1;
                }
                needs_render = true;
            }

            Key::ArrowUp => {
                editor.clear_status();
                move_up(&buffer.data[..buffer.len], &mut editor);
                needs_render = true;
            }

            Key::ArrowDown => {
                editor.clear_status();
                move_down(&buffer.data[..buffer.len], &mut editor);
                needs_render = true;
            }

            Key::Home => {
                editor.clear_status();
                editor.cursor = line_start(&buffer.data[..buffer.len], editor.cursor);
                needs_render = true;
            }

            Key::End => {
                editor.clear_status();
                editor.cursor = line_end(&buffer.data[..buffer.len], editor.cursor);
                needs_render = true;
            }

            Key::PageUp => {
                editor.clear_status();
                for _ in 0..text_rows() - 1 {
                    move_up(&buffer.data[..buffer.len], &mut editor);
                }
                needs_render = true;
            }

            Key::PageDown => {
                editor.clear_status();
                for _ in 0..text_rows() - 1 {
                    move_down(&buffer.data[..buffer.len], &mut editor);
                }
                needs_render = true;
            }

            Key::Control(b'o') => {
                undo_break();
                save(buffer, &mut editor);
                needs_render = true;
            }

            Key::Control(b'z') => {
                undo(buffer, &mut editor);
                needs_render = true;
            }

            Key::Control(b'y') => {
                redo(buffer, &mut editor);
                needs_render = true;
            }

            Key::Control(b'f') => {
                editor.mode = Mode::Search;
                editor.prompt_len = 0;
                editor.clear_status();
                undo_break();
                needs_render = true;
            }

            Key::Control(b'r') => {
                editor.mode = Mode::ReplaceSearch;
                editor.prompt_len = 0;
                editor.clear_status();
                undo_break();
                needs_render = true;
            }

            Key::Control(b'x') => {
                if editor.dirty {
                    editor.mode = Mode::ConfirmExit;
                    editor.set_status(b"Save modified buffer? Y=yes N=no ^C=cancel");
                    needs_render = true;
                } else {
                    return Ok(Outcome {
                        saved: editor.saved,
                    });
                }
            }

            Key::Control(b'k') => {
                cut_line(buffer, &mut editor);
                needs_render = true;
            }

            Key::Control(b'u') => {
                paste(buffer, &mut editor);
                needs_render = true;
            }

            Key::Control(b'g') => {
                editor.set_status(
                    b"^O save  ^X exit  ^K cut  ^U paste  ^Z undo  ^Y redo  ^F find  ^R replace",
                );
                needs_render = true;
            }

            Key::Control(b'c') => {
                editor.clear_status();
                needs_render = true;
            }

            Key::LayoutChanged | Key::Escape | Key::Control(_) | Key::PrintScreen => {
                editor.clear_status();
                needs_render = true;
            }
        }
    }
}

fn pause() {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
    }

    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    core::hint::spin_loop();
}

fn record_insert(
    pos: usize,
    bytes: &[u8],
    cursor_before: usize,
    cursor_after: usize,
    mergeable: bool,
) {
    let stored = bytes.len().min(UNDO_DATA);
    let state = undo_state();

    if mergeable && state.merge && state.applied == state.count && state.applied > 0 {
        let idx = state.at(state.applied - 1);
        let last = &mut state.entries[idx];
        if last.kind == UNDO_INSERT
            && last.old_len == last.new_len
            && last.pos + last.old_len == pos
            && last.old_len + stored <= UNDO_DATA
        {
            last.data[last.old_len..last.old_len + stored].copy_from_slice(&bytes[..stored]);
            last.old_len += stored;
            last.new_len += stored;
            last.cursor_after = cursor_after;
            return;
        }
    }

    let mut entry = UndoEntry::empty();
    entry.kind = UNDO_INSERT;
    entry.pos = pos;
    entry.old_len = bytes.len();
    entry.new_len = stored;
    entry.cursor_before = cursor_before;
    entry.cursor_after = cursor_after;
    entry.data[..stored].copy_from_slice(&bytes[..stored]);
    state.push(entry, mergeable);
}

fn record_delete(
    pos: usize,
    bytes: &[u8],
    cursor_before: usize,
    cursor_after: usize,
    mergeable: bool,
) {
    if bytes.len() > UNDO_DATA {
        undo_state().merge = false;
        return;
    }

    let state = undo_state();

    if mergeable && state.merge && state.applied == state.count && state.applied > 0 {
        let idx = state.at(state.applied - 1);
        let last = &mut state.entries[idx];
        if last.kind == UNDO_DELETE && last.pos + last.old_len == pos && last.old_len + bytes.len() <= UNDO_DATA {
            let old = last.old_len;
            let mut i = old;
            while i > 0 {
                last.data[i - 1 + bytes.len()] = last.data[i - 1];
                i -= 1;
            }
            last.data[..bytes.len()].copy_from_slice(bytes);
            last.pos = pos;
            last.old_len = old + bytes.len();
            last.cursor_after = cursor_after;
            return;
        }
        if last.kind == UNDO_DELETE && last.pos == pos && last.old_len + bytes.len() <= UNDO_DATA {
            last.data[last.old_len..last.old_len + bytes.len()].copy_from_slice(bytes);
            last.old_len += bytes.len();
            last.cursor_after = cursor_after;
            return;
        }
    }

    let mut entry = UndoEntry::empty();
    entry.kind = UNDO_DELETE;
    entry.pos = pos;
    entry.old_len = bytes.len();
    entry.cursor_before = cursor_before;
    entry.cursor_after = cursor_after;
    entry.data[..bytes.len()].copy_from_slice(bytes);
    state.push(entry, mergeable);
}

fn apply_inverse(buffer: &mut Buffer, entry: &UndoEntry) {
    match entry.kind {
        UNDO_INSERT => buffer.delete(entry.pos, entry.old_len),
        UNDO_DELETE => {
            buffer.insert(entry.pos, &entry.data[..entry.old_len]);
        }
        UNDO_REPLACE => {
            buffer.delete(entry.pos, entry.new_len);
            buffer.insert(entry.pos, &entry.data[..entry.old_len]);
        }
        _ => {}
    }
}

fn apply_forward(buffer: &mut Buffer, entry: &UndoEntry) -> bool {
    match entry.kind {
        UNDO_INSERT => {
            if entry.new_len != entry.old_len {
                return false;
            }
            buffer.insert(entry.pos, &entry.data[..entry.new_len])
        }
        UNDO_DELETE => {
            buffer.delete(entry.pos, entry.old_len);
            true
        }
        UNDO_REPLACE => {
            buffer.delete(entry.pos, entry.old_len);
            if entry.old_len + entry.new_len > UNDO_DATA {
                return false;
            }
            buffer.insert(
                entry.pos,
                &entry.data[entry.old_len..entry.old_len + entry.new_len],
            )
        }
        _ => false,
    }
}

fn undo(buffer: &mut Buffer, editor: &mut Editor) {
    let state = undo_state();
    if state.applied == 0 {
        state.merge = false;
        editor.set_status(b"Nothing to undo");
        return;
    }

    state.applied -= 1;
    let idx = state.at(state.applied);
    let entry = state.entries[idx];
    state.merge = false;
    apply_inverse(buffer, &entry);
    editor.cursor = entry.cursor_before.min(buffer.len);
    editor.dirty = true;
    editor.set_status(b"Undo");
}

fn redo(buffer: &mut Buffer, editor: &mut Editor) {
    let state = undo_state();
    if state.applied >= state.count {
        state.merge = false;
        editor.set_status(b"Nothing to redo");
        return;
    }

    let idx = state.at(state.applied);
    let entry = state.entries[idx];
    state.applied += 1;
    state.merge = false;

    if !apply_forward(buffer, &entry) {
        state.applied -= 1;
        editor.set_status(b"Redo unavailable: edit is too large");
        return;
    }

    editor.cursor = entry.cursor_after.min(buffer.len);
    editor.dirty = true;
    editor.set_status(b"Redo");
}

fn undo_break() {
    undo_state().merge = false;
}

fn find_at(editor: &Editor, data: &[u8], from: usize) -> Option<usize> {
    let needle = &editor.find[..editor.find_len];
    if needle.is_empty() || needle.len() > data.len() {
        return None;
    }

    let last = data.len() - needle.len();
    let mut index = from.min(last);

    loop {
        if &data[index..index + needle.len()] == needle {
            return Some(index);
        }
        if index == last {
            return None;
        }
        index += 1;
    }
}

fn search_from(editor: &Editor, data: &[u8], from: usize) -> (Option<usize>, bool) {
    if let Some(pos) = find_at(editor, data, from) {
        return (Some(pos), false);
    }

    if from > 0 {
        if let Some(pos) = find_at(editor, data, 0) {
            if pos < from {
                return (Some(pos), true);
            }
        }
    }

    (None, false)
}

fn replace_at(buffer: &mut Buffer, editor: &mut Editor, pos: usize) -> bool {
    let old_len = editor.find_len;
    let new_len = editor.replace_len;

    if old_len + new_len > UNDO_DATA || pos + old_len > buffer.len {
        editor.set_status(b"Replacement is too long");
        return false;
    }

    let mut entry = UndoEntry::empty();
    entry.kind = UNDO_REPLACE;
    entry.pos = pos;
    entry.old_len = old_len;
    entry.new_len = new_len;
    entry.cursor_before = editor.cursor;
    entry.data[..old_len].copy_from_slice(&buffer.data[pos..pos + old_len]);
    entry.data[old_len..old_len + new_len]
        .copy_from_slice(&editor.replace[..new_len]);

    buffer.delete(pos, old_len);
    buffer.insert(pos, &editor.replace[..new_len]);
    editor.cursor = pos + new_len;
    entry.cursor_after = editor.cursor;
    editor.dirty = true;
    undo_state().push(entry, false);
    true
}

fn handle_find_key(buffer: &mut Buffer, editor: &mut Editor, key: Key) {
    match editor.mode {
        Mode::Search => match key {
            Key::Character(ch) if ch >= 0x20 => {
                if editor.prompt_len < QUERY_CAPACITY {
                    editor.prompt[editor.prompt_len] = ch;
                    editor.prompt_len += 1;
                }
            }
            Key::Backspace => {
                editor.prompt_len = editor.prompt_len.saturating_sub(1);
            }
            Key::Enter => commit_search(buffer, editor),
            Key::Escape | Key::Control(b'c') => {
                editor.mode = Mode::Edit;
                editor.clear_status();
            }
            Key::None => pause(),
            _ => {}
        },
        Mode::ReplaceSearch => match key {
            Key::Character(ch) if ch >= 0x20 => {
                if editor.prompt_len < QUERY_CAPACITY {
                    editor.prompt[editor.prompt_len] = ch;
                    editor.prompt_len += 1;
                }
            }
            Key::Backspace => {
                editor.prompt_len = editor.prompt_len.saturating_sub(1);
            }
            Key::Enter => {
                if editor.prompt_len == 0 {
                    editor.set_status(b"Empty search string");
                    return;
                }
                editor.find_len = editor.prompt_len;
                editor.find[..editor.find_len]
                    .copy_from_slice(&editor.prompt[..editor.find_len]);
                editor.prompt_len = 0;
                editor.mode = Mode::ReplaceWith;
                editor.clear_status();
            }
            Key::Escape | Key::Control(b'c') => {
                editor.mode = Mode::Edit;
                editor.clear_status();
            }
            Key::None => pause(),
            _ => {}
        },
        Mode::ReplaceWith => match key {
            Key::Character(ch) if ch >= 0x20 => {
                if editor.prompt_len < QUERY_CAPACITY {
                    editor.prompt[editor.prompt_len] = ch;
                    editor.prompt_len += 1;
                }
            }
            Key::Backspace => {
                editor.prompt_len = editor.prompt_len.saturating_sub(1);
            }
            Key::Enter => {
                editor.replace_len = editor.prompt_len;
                editor.replace[..editor.replace_len]
                    .copy_from_slice(&editor.prompt[..editor.replace_len]);
                editor.prompt_len = 0;
                editor.replaced = 0;
                let from = editor.cursor.min(buffer.len);
                let (found, wrapped) = search_from(editor, &buffer.data[..buffer.len], from);
                match found {
                    Some(pos) => {
                        editor.match_pos = pos;
                        editor.cursor = pos;
                        editor.mode = Mode::ReplaceConfirm;
                        if wrapped {
                            editor.set_status(b"Search wrapped");
                        } else {
                            editor.clear_status();
                        }
                    }
                    None => {
                        editor.mode = Mode::Edit;
                        editor.set_status(b"Not found");
                    }
                }
            }
            Key::Escape | Key::Control(b'c') => {
                editor.mode = Mode::Edit;
                editor.clear_status();
            }
            Key::None => pause(),
            _ => {}
        },
        Mode::ReplaceConfirm => match key {
            Key::Character(b'y') | Key::Character(b'Y') => replace_and_next(buffer, editor),
            Key::Character(b'n') | Key::Character(b'N') => skip_and_next(buffer, editor),
            Key::Character(b'a') | Key::Character(b'A') => replace_all(buffer, editor),
            Key::Escape | Key::Control(b'c') => {
                editor.mode = Mode::Edit;
                editor.clear_status();
            }
            Key::None => pause(),
            _ => {}
        },
        _ => {}
    }
}

fn commit_search(buffer: &Buffer, editor: &mut Editor) {
    if editor.prompt_len == 0 {
        editor.set_status(b"Empty search string");
        return;
    }

    editor.find_len = editor.prompt_len;
    editor.find[..editor.find_len].copy_from_slice(&editor.prompt[..editor.find_len]);
    let from = editor.cursor.min(buffer.len);
    let (found, wrapped) = search_from(editor, &buffer.data[..buffer.len], from);

    match found {
        Some(pos) => {
            editor.cursor = pos;
            editor.mode = Mode::Edit;
            if wrapped {
                editor.set_status(b"Search wrapped");
            } else {
                editor.clear_status();
            }
        }
        None => {
            editor.mode = Mode::Edit;
            editor.set_status(b"Not found");
        }
    }
}

fn replace_and_next(buffer: &mut Buffer, editor: &mut Editor) {
    let pos = editor.match_pos;
    if pos + editor.find_len > buffer.len {
        editor.mode = Mode::Edit;
        editor.set_status(b"Not found");
        return;
    }

    if replace_at(buffer, editor, pos) {
        editor.replaced += 1;
    }

    let from = (pos + editor.replace_len).min(buffer.len);
    let (found, _) = search_from(editor, &buffer.data[..buffer.len], from);
    match found {
        Some(next) => {
            editor.match_pos = next;
            editor.cursor = next;
        }
        None => {
            editor.mode = Mode::Edit;
            editor.cursor = from.min(buffer.len);
            report_replaced(editor);
        }
    }
}

fn skip_and_next(buffer: &Buffer, editor: &mut Editor) {
    let from = (editor.match_pos + editor.find_len).min(buffer.len);
    let (found, _) = search_from(editor, &buffer.data[..buffer.len], from);
    match found {
        Some(next) => {
            editor.match_pos = next;
            editor.cursor = next;
        }
        None => {
            editor.mode = Mode::Edit;
            report_replaced(editor);
        }
    }
}

fn replace_all(buffer: &mut Buffer, editor: &mut Editor) {
    let mut pos = 0usize;
    let mut count = 0usize;

    loop {
        let (found, _) = search_from(editor, &buffer.data[..buffer.len], pos);
        let Some(index) = found else {
            break;
        };

        if index + editor.find_len > buffer.len {
            break;
        }

        if !replace_at(buffer, editor, index) {
            break;
        }

        count += 1;
        pos = index + editor.replace_len;
        if pos > buffer.len {
            break;
        }
    }

    editor.replaced += count;
    editor.mode = Mode::Edit;
    editor.cursor = pos.min(buffer.len);
    report_replaced(editor);
}

fn report_replaced(editor: &mut Editor) {
    let mut message = [0u8; MAX_WIDTH];
    let mut len = 0usize;
    push(&mut message, &mut len, b"Replaced: ");
    push_dec(&mut message, &mut len, editor.replaced);
    editor.set_status(&message[..len]);
    editor.replaced = 0;
}


fn insert_bytes(buffer: &mut Buffer, editor: &mut Editor, bytes: &[u8], mergeable: bool) {
    if bytes.is_empty() {
        return;
    }

    let before = editor.cursor;
    if buffer.insert(editor.cursor, bytes) {
        editor.cursor += bytes.len();
        editor.dirty = true;
        let after = editor.cursor;
        record_insert(before, bytes, before, after, mergeable);
    } else {
        editor.set_status(b"Buffer full: file is too large");
    }
}

fn delete_before(buffer: &mut Buffer, editor: &mut Editor) {
    if editor.cursor > 0 {
        let pos = editor.cursor - 1;
        let byte = buffer.data[pos];
        let before = editor.cursor;
        buffer.delete(pos, 1);
        editor.cursor = pos;
        editor.dirty = true;
        record_delete(pos, &[byte], before, editor.cursor, true);
    }
}

fn delete_at(buffer: &mut Buffer, editor: &mut Editor) {
    if editor.cursor < buffer.len {
        let pos = editor.cursor;
        let byte = buffer.data[pos];
        let before = editor.cursor;
        buffer.delete(pos, 1);
        editor.dirty = true;
        record_delete(pos, &[byte], before, editor.cursor, true);
    }
}

fn line_start(data: &[u8], pos: usize) -> usize {
    let mut index = pos.min(data.len());

    while index > 0 && data[index - 1] != b'\n' {
        index -= 1;
    }

    index
}

fn line_end(data: &[u8], pos: usize) -> usize {
    let mut index = pos.min(data.len());

    while index < data.len() && data[index] != b'\n' {
        index += 1;
    }

    index
}

fn line_number(data: &[u8], pos: usize) -> usize {
    data[..pos.min(data.len())]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
}

fn move_up(data: &[u8], editor: &mut Editor) {
    let start = line_start(data, editor.cursor);

    if start == 0 {
        return;
    }

    let previous_end = start - 1;
    let previous_start = line_start(data, previous_end);
    let column = editor.cursor - start;
    let previous_len = previous_end - previous_start;

    editor.cursor = previous_start + column.min(previous_len);
}

fn move_down(data: &[u8], editor: &mut Editor) {
    let end = line_end(data, editor.cursor);

    if end >= data.len() {
        return;
    }

    let start = line_start(data, editor.cursor);
    let column = editor.cursor - start;
    let next_start = end + 1;
    let next_end = line_end(data, next_start);

    editor.cursor = next_start + column.min(next_end - next_start);
}

fn cut_line(buffer: &mut Buffer, editor: &mut Editor) {
    let start = line_start(&buffer.data[..buffer.len], editor.cursor);
    let end = line_end(&buffer.data[..buffer.len], editor.cursor);
    let has_newline = end < buffer.len;
    let content_len = end - start;
    let cut_len = content_len + if has_newline { 1 } else { 0 };

    if cut_len > CUT_CAPACITY {
        editor.set_status(b"Line is too long for the cut buffer");
        return;
    }

    editor.cut[..content_len].copy_from_slice(&buffer.data[start..end]);
    editor.cut_len = content_len;

    if has_newline {
        editor.cut[content_len] = b'\n';
        editor.cut_len += 1;
    }

    if editor.cut_len == 0 {
        editor.set_status(b"Nothing to cut");
        return;
    }

    let before = editor.cursor;
    buffer.delete(start, cut_len);
    editor.cursor = start.min(buffer.len);
    editor.dirty = true;
    record_delete(start, &editor.cut[..editor.cut_len], before, editor.cursor, false);
    editor.set_status(b"Cut current line  (^U to paste)");
}

fn paste(buffer: &mut Buffer, editor: &mut Editor) {
    if editor.cut_len == 0 {
        editor.set_status(b"Nothing to paste");
        return;
    }

    let before = editor.cursor;
    if buffer.insert(editor.cursor, &editor.cut[..editor.cut_len]) {
        editor.cursor += editor.cut_len;
        editor.dirty = true;
        let after = editor.cursor;
        record_insert(before, &editor.cut[..editor.cut_len], before, after, false);
    } else {
        editor.set_status(b"Buffer full: cannot paste");
    }
}

fn save_ext4_file(path: &[u8], text: &[u8]) -> Result<(), &'static [u8]> {
    use crate::fs::ext4::{AtaDevice, Ext4, Ext4Error};

    let device = AtaDevice::selected();
    let ext4 = Ext4::mount_read_write(
        &device,
        crate::disk::selected_lba(),
        crate::disk::selected_sectors(),
    )
    .map_err(|error| match error {
        Ext4Error::UnsafeWrite => {
            b"ext4 write disabled: unsafe features" as &'static [u8]
        }
        Ext4Error::ReadOnly => b"ext4 is read-only" as &'static [u8],
        _ => b"ext4 mount failed" as &'static [u8],
    })?;

    match ext4.write_file_path(path, text) {
        Ok(_) => Ok(()),
        Err(Ext4Error::NoSpace) => Err(b"ext4: no free space"),
        Err(Ext4Error::UnsupportedFeature) => {
            Err(b"ext4: operation not supported")
        }
        Err(Ext4Error::ReadOnly) => Err(b"ext4 is read-only"),
        Err(_) => Err(b"ext4 write failed"),
    }
}

/// Сохраняет текст (CP866) по указанному пути.
///
/// Возвращает размер записанного UTF-8 текста в байтах.
pub fn save_text(path: &[u8], text: &[u8]) -> Result<usize, &'static [u8]> {
    if !crate::auth::can_write(path) {
        return Err(b"permission denied. use elev tedit");
    }

    let utf8 = unsafe { &mut *core::ptr::addr_of_mut!(UTF8) };
    let utf8_len = exfat::cp866_to_utf8(text, utf8);

    match crate::disk::selected_kind() {
        crate::disk::FsKind::Exfat => {
            exfat::save_file(path, &utf8[..utf8_len])
                .map_err(|error| error.message())?;
        }
        crate::disk::FsKind::Ext4 => {
            save_ext4_file(path, &utf8[..utf8_len])?;
        }
        crate::disk::FsKind::Other => {
            return Err(b"unsupported filesystem");
        }
    }

    Ok(utf8_len)
}

/// Сохраняет двоичные данные по указанному пути.
pub fn save_binary(path: &[u8], data: &[u8]) -> Result<usize, &'static [u8]> {
    if !crate::auth::can_write(path) {
        return Err(b"permission denied. use elev");
    }

    match crate::disk::selected_kind() {
        crate::disk::FsKind::Exfat => {
            exfat::save_file(path, data).map_err(|error| error.message())?;
        }
        crate::disk::FsKind::Ext4 => {
            save_ext4_file(path, data)?;
        }
        crate::disk::FsKind::Other => {
            return Err(b"unsupported filesystem");
        }
    }

    Ok(data.len())
}

/// Сохраняет файл GUI-редактора.
///
/// Путь может быть относительным (тогда он считается от текущего каталога)
/// или абсолютным, как в команде `tedit`.
pub fn gui_save(path: &[u8], text: &[u8]) -> Result<usize, &'static [u8]> {
    let mut resolved = [0u8; 512];
    let Some(length) = crate::shell::resolve_path(path, &mut resolved) else {
        return Err(b"path is too long");
    };

    if resolved[..length].starts_with(b"/dsk/") {
        if !crate::auth::can_write(&resolved[..length]) {
            return Err(b"permission denied. use elev tedit");
        }

        let mut location_path = [0u8; 512];
        let location = crate::shell::parse_file_location(
            &resolved[..length],
            &mut location_path,
        )?;
        let utf8 = unsafe { &mut *core::ptr::addr_of_mut!(UTF8) };
        let utf8_len = exfat::cp866_to_utf8(text, utf8);
        crate::fs::write_file(&location, &utf8[..utf8_len])
            .map_err(|error| error.message())?;
        return Ok(utf8_len);
    }

    if crate::shell::reserved_path(&resolved[..length]) {
        return Err(b"reserved path");
    }

    save_text(&resolved[..length], text)
}

/// Сохраняет двоичный файл GUI-приложения (например, картинку Paint).
///
/// Путь разрешается так же, как у `gui_save`, но содержимое не
/// перекодируется в UTF-8: байты пишутся как есть.
pub fn gui_save_binary(path: &[u8], data: &[u8]) -> Result<usize, &'static [u8]> {
    let mut resolved = [0u8; 512];
    let Some(length) = crate::shell::resolve_path(path, &mut resolved) else {
        return Err(b"path is too long");
    };

    if resolved[..length].starts_with(b"/dsk/") {
        if !crate::auth::can_write(&resolved[..length]) {
            return Err(b"permission denied. use elev");
        }

        let mut location_path = [0u8; 512];
        let location = crate::shell::parse_file_location(
            &resolved[..length],
            &mut location_path,
        )?;
        crate::fs::write_file(&location, data)
            .map_err(|error| error.message())?;
        return Ok(data.len());
    }

    if crate::shell::reserved_path(&resolved[..length]) {
        return Err(b"reserved path");
    }

    save_binary(&resolved[..length], data)
}

fn save(buffer: &Buffer, editor: &mut Editor) -> bool {
    match save_text(editor.name, &buffer.data[..buffer.len]) {
        Ok(utf8_len) => {
            editor.dirty = false;
            editor.saved = true;
            editor.new_file = false;

            let mut line = [b' '; MAX_WIDTH];
            let mut len = 0usize;
            push(&mut line, &mut len, b"Saved: ");
            push(&mut line, &mut len, editor.name);
            push(&mut line, &mut len, b" (");
            push_dec(&mut line, &mut len, utf8_len);
            push(&mut line, &mut len, b" bytes)");
            editor.set_status(&line[..len]);

            true
        }
        Err(error) => {
            let mut line = [b' '; MAX_WIDTH];
            let mut len = 0usize;
            push(&mut line, &mut len, b"Save failed: ");
            push(&mut line, &mut len, error);
            editor.set_status(&line[..len]);

            false
        }
    }
}


fn ensure_visible(data: &[u8], editor: &mut Editor) {
    if editor.cursor > data.len() {
        editor.cursor = data.len();
    }

    if editor.top_offset > data.len() {
        editor.top_offset = data.len();
    }

    if editor.cursor < editor.top_offset {
        editor.top_offset = visual_row_start(data, editor.cursor);
    }

    let mut guard = 0usize;

    loop {
        let (row, _) = cursor_screen(data, editor);

        if row < text_rows() {
            break;
        }

        let next = next_row_start(data, editor.top_offset);

        if next <= editor.top_offset {
            editor.top_offset = editor.cursor;
            break;
        }

        editor.top_offset = next;
        guard += 1;

        if guard > MAX_TEXT {
            break;
        }
    }
}

/// Позиция курсора на экране относительно начала области текста.
fn cursor_screen(data: &[u8], editor: &Editor) -> (usize, usize) {
    let from = editor.top_offset.min(data.len());
    let to = editor.cursor.min(data.len());

    if to < from {
        return (0, 0);
    }

    let (row, col) = visual_distance(data, from, to);

    // Позиция сразу после 80-го символа — это «ожидание переноса»:
    // показываем курсор на последнем знакоместе той же строки.
    if col == width() {
        (row, width() - 1)
    } else {
        (row, col)
    }
}

fn visual_distance(data: &[u8], from: usize, to: usize) -> (usize, usize) {
    let mut row = 0usize;
    let mut col = 0usize;
    let mut pos = from;

    while pos < to {
        if data[pos] == b'\n' {
            row += 1;
            col = 0;
        } else {
            if col == width() {
                row += 1;
                col = 0;
            }

            col += 1;
        }

        pos += 1;
    }

    (row, col)
}

/// Начало визуальной строки, в которой находится позиция `target`.
fn visual_row_start(data: &[u8], target: usize) -> usize {
    let target = target.min(data.len());
    let mut row_start = 0usize;
    let mut col = 0usize;
    let mut pos = 0usize;

    while pos < target {
        if data[pos] == b'\n' {
            pos += 1;
            row_start = pos;
            col = 0;
        } else {
            if col == width() {
                row_start = pos;
                col = 0;
            }

            pos += 1;
            col += 1;
        }
    }

    row_start
}

/// Начало следующей визуальной строки после `offset`.
fn next_row_start(data: &[u8], offset: usize) -> usize {
    let mut pos = offset.min(data.len());
    let mut col = 0usize;

    while pos < data.len() {
        if data[pos] == b'\n' {
            return pos + 1;
        }

        pos += 1;
        col += 1;

        if col == width() {
            if pos < data.len() && data[pos] == b'\n' {
                return pos + 1;
            }

            return pos;
        }
    }

    data.len()
}


fn render(buffer: &Buffer, editor: &mut Editor) {
    let data = &buffer.data[..buffer.len];

    // Заголовок.
    let mut title = [b' '; MAX_WIDTH];
    let mut title_len = 0usize;
    push(&mut title, &mut title_len, b"  tedit  ");
    push(&mut title, &mut title_len, editor.name);

    if editor.new_file {
        push(&mut title, &mut title_len, b"  [New]");
    }

    if editor.dirty {
        push(&mut title, &mut title_len, b"  [Modified]");
    }

    vga::write_row(TITLE_ROW, &title, vga::COLOR_INVERSE);

    // Область текста: каждая экранная строка собирается целиком, поэтому
    // неизменившиеся ячейки не перерисовываются.
    let mut pos = editor.top_offset.min(data.len());

    for screen_row in 0..text_rows() {
        let mut line = [b' '; MAX_WIDTH];
        let mut col = 0usize;

        while col < width() && pos < data.len() && data[pos] != b'\n' {
            line[col] = match data[pos] {
                b'\t' => b' ',
                0x20..=0x7e | 0x80..=0xff => data[pos],
                _ => b'.',
            };

            pos += 1;
            col += 1;
        }

        vga::write_row(TEXT_TOP + screen_row, &line, vga::COLOR_NORMAL);

        if pos < data.len() && data[pos] == b'\n' {
            pos += 1;
        }
    }

    // Строка состояния.
    let mut status = [b' '; MAX_WIDTH];
    let mut status_len = 0usize;

    if matches!(
        editor.mode,
        Mode::Search | Mode::ReplaceSearch | Mode::ReplaceWith | Mode::ReplaceConfirm
    ) {
        if editor.mode == Mode::ReplaceConfirm {
            push(
                &mut status,
                &mut status_len,
                b"Replace? Y=yes N=no A=all Esc=cancel",
            );
        } else {
            let label: &[u8] = match editor.mode {
                Mode::Search => b"Find: ",
                Mode::ReplaceSearch => b"Replace - find: ",
                _ => b"Replace with: ",
            };
            push(&mut status, &mut status_len, label);
            push(
                &mut status,
                &mut status_len,
                &editor.prompt[..editor.prompt_len],
            );
        }
    } else if editor.status_len > 0 {
        push(
            &mut status,
            &mut status_len,
            &editor.status[..editor.status_len],
        );
    } else {
        let name = if editor.name.len() > 30 {
            &editor.name[..30]
        } else {
            editor.name
        };

        push(&mut status, &mut status_len, b" ");
        push(&mut status, &mut status_len, name);
        push(&mut status, &mut status_len, b"  Ln ");
        push_dec(
            &mut status,
            &mut status_len,
            line_number(data, editor.cursor) + 1,
        );
        push(&mut status, &mut status_len, b"/");
        push_dec(
            &mut status,
            &mut status_len,
            line_number(data, data.len()) + 1,
        );
        push(&mut status, &mut status_len, b", Col ");
        push_dec(
            &mut status,
            &mut status_len,
            editor.cursor - line_start(data, editor.cursor) + 1,
        );

        if editor.dirty {
            push(&mut status, &mut status_len, b"  [Modified]");
        }

        if editor.truncated {
            push(&mut status, &mut status_len, b"  [Truncated]");
        }
    }

    vga::write_row(status_row(), &status, vga::COLOR_INVERSE);

    // Подсказка по клавишам.
    let mut help = [b' '; MAX_WIDTH];
    let mut help_len = 0usize;

    if matches!(
        editor.mode,
        Mode::Search | Mode::ReplaceSearch | Mode::ReplaceWith | Mode::ReplaceConfirm
    ) {
        let text: &[u8] = if editor.mode == Mode::ReplaceConfirm {
            b"Y=yes  N=no  A=all  Esc=cancel"
        } else {
            b"Enter=accept  Esc=cancel  Backspace=erase"
        };
        push(&mut help, &mut help_len, text);
    } else {
        push(
            &mut help,
            &mut help_len,
            b"^O Save  ^X Exit  ^K Cut  ^U Paste  ^Z Undo  ^Y Redo  ^F Find  ^R Replace  ^G Help",
        );
    }
    vga::write_row(help_row(), &help, vga::COLOR_INVERSE);

    // Аппаратный курсор.
    if matches!(
        editor.mode,
        Mode::Search | Mode::ReplaceSearch | Mode::ReplaceWith
    ) {
        let label_len = match editor.mode {
            Mode::Search => 6,
            Mode::ReplaceSearch => 16,
            _ => 14,
        };
        vga::set_cursor(status_row(), (label_len + editor.prompt_len).min(width() - 1));
    } else {
        let (cursor_row, cursor_col) = cursor_screen(data, editor);
        vga::set_cursor(TEXT_TOP + cursor_row.min(text_rows() - 1), cursor_col);
    }
}


fn push<const N: usize>(out: &mut [u8; N], len: &mut usize, bytes: &[u8]) {
    for &byte in bytes {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }
}

fn push_dec<const N: usize>(out: &mut [u8; N], len: &mut usize, value: usize) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;
    let mut value = value;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;
        push(out, len, &[digits[count]]);
    }
}



/// Возвращает размер файла на выбранном ext4-разделе.
fn ext4_binary_size(path: &[u8]) -> Result<u64, FsError> {
    let size = with_ext4_inode(path, |_, _, size| Ok(size))?;
    Ok(size)
}

/// Читает часть файла на выбранном ext4-разделе.
fn ext4_read_binary(
    path: &[u8],
    offset: u64,
    output: &mut [u8],
) -> Result<usize, FsError> {
    with_ext4_inode(path, |ext4, inode, _| {
        ext4.read_file(inode, offset, output)
            .map_err(|_| FsError::BadGeometry)
    })
}

/// Выполняет действие с inode файла, пока смонтированный том ещё жив.
fn with_ext4_inode<T, F>(path: &[u8], action: F) -> Result<T, FsError>
where
    F: FnOnce(
        &crate::fs::ext4::Ext4<'_, crate::fs::ext4::AtaDevice>,
        u32,
        u64,
    ) -> Result<T, FsError>,
{
    use crate::fs::ext4::{AtaDevice, Ext4};

    let device = AtaDevice::selected();
    let ext4 = Ext4::mount(
        &device,
        crate::disk::selected_lba(),
        crate::disk::selected_sectors(),
    )
    .map_err(|_| FsError::BadGeometry)?;

    let mut inode_number = 2u32;

    for component in path.split(|&byte| byte == b'/') {
        if component.is_empty() || component == b"." {
            continue;
        }

        inode_number = ext4
            .find_directory_entry(inode_number, component)
            .map_err(|_| FsError::BadGeometry)?
            .ok_or(FsError::PathNotFound)?;
    }

    let inode = ext4
        .read_inode(inode_number)
        .map_err(|_| FsError::BadGeometry)?;

    if inode.is_directory || inode.mode & 0xF000 != 0x8000 {
        return Err(FsError::NotAFile);
    }

    action(&ext4, inode_number, inode.size)
}

/// Возвращает размер двоичного файла.
pub fn binary_size(name: &[u8]) -> Result<u64, &'static [u8]> {
    let mut path = [0u8; 512];
    let Some(path_len) = crate::shell::resolve_path(name, &mut path) else {
        return Err(b"path is too long");
    };
    let path = &path[..path_len];

    if path.starts_with(b"/dsk/") {
        let mut location_path = [0u8; 512];
        let location =
            crate::shell::parse_file_location(path, &mut location_path)?;
        return crate::fs::file_size(&location).map_err(|error| error.message());
    }

    match crate::disk::selected_kind() {
        crate::disk::FsKind::Ext4 => ext4_binary_size(path)
            .map_err(|error| error.message()),
        crate::disk::FsKind::Exfat => crate::fs::exfat::file_size(path)
            .map_err(|error| error.message()),
        crate::disk::FsKind::Other => Err(b"unsupported filesystem"),
    }
}

/// Читает часть двоичного файла по смещению.
pub fn read_binary(
    name: &[u8],
    offset: u64,
    output: &mut [u8],
) -> Result<usize, &'static [u8]> {
    let mut path = [0u8; 512];
    let Some(path_len) = crate::shell::resolve_path(name, &mut path) else {
        return Err(b"path is too long");
    };
    let path = &path[..path_len];

    if path.starts_with(b"/dsk/") {
        let mut location_path = [0u8; 512];
        let location =
            crate::shell::parse_file_location(path, &mut location_path)?;
        return crate::fs::read_file_at(&location, offset, output)
            .map_err(|error| error.message());
    }

    match crate::disk::selected_kind() {
        crate::disk::FsKind::Ext4 => ext4_read_binary(path, offset, output)
            .map_err(|error| error.message()),
        crate::disk::FsKind::Exfat => crate::fs::exfat::read_file_at(
            path, offset, output,
        )
        .map_err(|error| error.message()),
        crate::disk::FsKind::Other => Err(b"unsupported filesystem"),
    }
}
