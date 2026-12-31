/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 *
 * Полноэкранный текстовый редактор tedit для ring 3.
 *
 * Текст хранится в CP866, при чтении и сохранении перекодируется из/в
 * UTF-8. Экран рисуется ANSI-последовательностями, поэтому редактор
 * одинаково работает в окне pterm и на консоли ядра.
 */

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <termios.h>
#include <unistd.h>

#define MAX_TEXT 65536
#define MAX_UTF8 (MAX_TEXT * 3)
#define QUERY_CAPACITY 128
#define CUT_CAPACITY 256
#define UNDO_ENTRIES 64
#define UNDO_DATA 256

enum key_kind {
    K_NONE,
    K_CHAR,
    K_ENTER,
    K_BACKSPACE,
    K_DELETE,
    K_TAB,
    K_ESCAPE,
    K_UP,
    K_DOWN,
    K_LEFT,
    K_RIGHT,
    K_HOME,
    K_END,
    K_PGUP,
    K_PGDN,
    K_CTRL,
};

struct key {
    enum key_kind kind;
    unsigned char ch;
};

static unsigned char text[MAX_TEXT];
static size_t text_len;
static char current_name[512];
static int term_cols = 80;
static int term_rows = 25;

static struct termios saved_termios;
static int raw_active;

static unsigned char cut_buffer[CUT_CAPACITY];
static size_t cut_len;

enum mode {
    M_EDIT,
    M_CONFIRM_EXIT,
    M_SEARCH,
    M_REPLACE_SEARCH,
    M_REPLACE_WITH,
    M_REPLACE_CONFIRM,
};

struct undo_entry {
    unsigned char kind;
    size_t pos;
    size_t old_len;
    size_t new_len;
    size_t cursor_before;
    size_t cursor_after;
    unsigned char data[UNDO_DATA];
};

static struct undo_entry undo_entries[UNDO_ENTRIES];
static int undo_head;
static int undo_count;
static int undo_applied;
static int undo_merge;

struct editor {
    size_t cursor;
    size_t top;
    int dirty;
    int saved;
    int new_file;
    int truncated;
    enum mode mode;
    unsigned char status[256];
    size_t status_len;
    unsigned char prompt[QUERY_CAPACITY];
    size_t prompt_len;
    unsigned char find[QUERY_CAPACITY];
    size_t find_len;
    unsigned char replace[QUERY_CAPACITY];
    size_t replace_len;
    size_t match_pos;
    unsigned int replaced;
};

static struct editor ed;

static int width(void) { return term_cols < 20 ? 20 : term_cols; }
static int text_rows(void) { return term_rows > 3 ? term_rows - 3 : 1; }
static int status_row(void) { return term_rows >= 2 ? term_rows - 2 : 0; }
static int help_row(void) { return term_rows >= 1 ? term_rows - 1 : 0; }

static void write_all(const void *data, size_t len)
{
    const unsigned char *p = (const unsigned char *)data;
    while (len > 0) {
        ssize_t n = write(STDOUT_FILENO, p, len);
        if (n <= 0) {
            if (n < 0 && errno == EINTR) continue;
            break;
        }
        p += n;
        len -= (size_t)n;
    }
}

static void write_str(const char *s) { write_all(s, strlen(s)); }

/* CP866 -> Unicode. */
static unsigned short cp866_to_unicode(unsigned char c)
{
    if (c <= 0x7e) return c;
    if (c >= 0x80 && c <= 0x8f) return (unsigned short)(0x0410 + (c - 0x80));
    if (c >= 0x90 && c <= 0x9f) return (unsigned short)(0x0420 + (c - 0x90));
    if (c >= 0xa0 && c <= 0xaf) return (unsigned short)(0x0430 + (c - 0xa0));
    if (c >= 0xe0 && c <= 0xef) return (unsigned short)(0x0440 + (c - 0xe0));
    if (c == 0xf0) return 0x0401;
    if (c == 0xf1) return 0x0451;
    if (c == 0xfc) return 0x2116;
    return '?';
}

static int unicode_to_cp866(unsigned short code)
{
    if (code >= 0x20 && code <= 0x7e) return code;
    if (code >= 0x0410 && code <= 0x041f) return 0x80 + (code - 0x0410);
    if (code >= 0x0420 && code <= 0x042f) return 0x90 + (code - 0x0420);
    if (code >= 0x0430 && code <= 0x043f) return 0xa0 + (code - 0x0430);
    if (code >= 0x0440 && code <= 0x044f) return 0xe0 + (code - 0x0440);
    if (code == 0x0401) return 0xf0;
    if (code == 0x0451) return 0xf1;
    if (code == 0x2116) return 0xfc;
    return '?';
}

static size_t decode_utf8_to_cp866(const unsigned char *input, size_t in_len,
                                   unsigned char *out, size_t out_cap, int *truncated)
{
    size_t i = 0, written = 0;
    while (i < in_len) {
        unsigned char b = input[i];
        unsigned short code = 0;
        size_t need = 0;
        if (b < 0x80) {
            code = b;
        } else if ((b & 0xe0) == 0xc0) {
            need = 2;
        } else if ((b & 0xf0) == 0xe0) {
            need = 3;
        } else {
            /* Не UTF-8: считаем байт CP866. */
            code = b;
        }
        if (need) {
            if (i + need > in_len) {
                code = b;
            } else {
                int ok = 1;
                for (size_t k = 1; k < need; k++) {
                    if ((input[i + k] & 0xc0) != 0x80) { ok = 0; break; }
                }
                if (!ok) {
                    code = b;
                } else if (need == 2) {
                    code = (unsigned short)(((b & 0x1f) << 6) |
                                            (input[i + 1] & 0x3f));
                } else {
                    code = (unsigned short)(((b & 0x0f) << 12) |
                                            ((input[i + 1] & 0x3f) << 6) |
                                            (input[i + 2] & 0x3f));
                }
            }
        }
        size_t step = (need && code != b) ? need : 1;
        if (written >= out_cap) {
            *truncated = 1;
            break;
        }
        out[written++] = (unsigned char)unicode_to_cp866(code);
        i += step;
    }
    return written;
}

static size_t encode_cp866_to_utf8(const unsigned char *input, size_t in_len,
                                   unsigned char *out, size_t out_cap)
{
    size_t written = 0;
    for (size_t i = 0; i < in_len; i++) {
        unsigned short code = cp866_to_unicode(input[i]);
        unsigned char tmp[3];
        size_t n;
        if (code < 0x80) {
            tmp[0] = (unsigned char)code;
            n = 1;
        } else if (code < 0x800) {
            tmp[0] = (unsigned char)(0xc0 | (code >> 6));
            tmp[1] = (unsigned char)(0x80 | (code & 0x3f));
            n = 2;
        } else {
            tmp[0] = (unsigned char)(0xe0 | (code >> 12));
            tmp[1] = (unsigned char)(0x80 | ((code >> 6) & 0x3f));
            tmp[2] = (unsigned char)(0x80 | (code & 0x3f));
            n = 3;
        }
        if (written + n > out_cap) break;
        memcpy(out + written, tmp, n);
        written += n;
    }
    return written;
}

static unsigned char utf8_buffer[MAX_UTF8];

static int load_file(void)
{
    int fd = open(current_name, O_RDONLY);
    if (fd < 0) {
        if (errno == ENOENT) {
            ed.new_file = 1;
            return 0;
        }
        return -1;
    }
    size_t total = 0;
    while (total < sizeof(utf8_buffer)) {
        ssize_t n = read(fd, utf8_buffer + total, sizeof(utf8_buffer) - total);
        if (n < 0) {
            if (errno == EINTR) continue;
            close(fd);
            return -1;
        }
        if (n == 0) break;
        total += (size_t)n;
    }
    if (total == sizeof(utf8_buffer)) {
        /* Проверяем, есть ли ещё данные. */
        unsigned char probe;
        if (read(fd, &probe, 1) > 0) ed.truncated = 1;
    }
    close(fd);
    int truncated = 0;
    text_len = decode_utf8_to_cp866(utf8_buffer, total, text, sizeof(text),
                                    &truncated);
    if (truncated) ed.truncated = 1;
    return 0;
}

static int save_file(void)
{
    size_t len = encode_cp866_to_utf8(text, text_len, utf8_buffer,
                                      sizeof(utf8_buffer));
    int fd = open(current_name, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (fd < 0) return -1;
    size_t done = 0;
    while (done < len) {
        ssize_t n = write(fd, utf8_buffer + done, len - done);
        if (n < 0) {
            if (errno == EINTR) continue;
            close(fd);
            return -1;
        }
        done += (size_t)n;
    }
    close(fd);
    ed.dirty = 0;
    ed.saved = 1;
    ed.new_file = 0;
    ed.status_len = 0;
    memcpy(ed.status, "Saved: ", 7);
    ed.status_len = 7;
    size_t name_len = strlen(current_name);
    if (name_len > 100) name_len = 100;
    memcpy(ed.status + ed.status_len, current_name, name_len);
    ed.status_len += name_len;
    return 0;
}

static size_t line_start(size_t pos)
{
    if (pos > text_len) pos = text_len;
    while (pos > 0 && text[pos - 1] != '\n') pos--;
    return pos;
}

static size_t line_end(size_t pos)
{
    if (pos > text_len) pos = text_len;
    while (pos < text_len && text[pos] != '\n') pos++;
    return pos;
}

static size_t line_number(size_t pos)
{
    size_t line = 0;
    if (pos > text_len) pos = text_len;
    for (size_t i = 0; i < pos; i++) if (text[i] == '\n') line++;
    return line;
}

static void set_status(const char *s)
{
    size_t n = strlen(s);
    if (n > sizeof(ed.status)) n = sizeof(ed.status);
    memcpy(ed.status, s, n);
    ed.status_len = n;
}

static void undo_break(void) { undo_merge = 0; }

static void undo_reset(void)
{
    undo_head = undo_count = undo_applied = 0;
    undo_merge = 0;
}

static void undo_push(unsigned char kind, size_t pos, const unsigned char *old_data,
                      size_t old_len, size_t new_len, size_t cursor_before,
                      size_t cursor_after, int mergeable)
{
    if (undo_applied < undo_count) undo_count = undo_applied;
    int slot;
    if (undo_count < UNDO_ENTRIES) {
        slot = (undo_head + undo_count) % UNDO_ENTRIES;
        undo_count++;
    } else {
        slot = undo_head;
        undo_head = (undo_head + 1) % UNDO_ENTRIES;
    }
    struct undo_entry *e = &undo_entries[slot];
    memset(e, 0, sizeof(*e));
    e->kind = kind;
    e->pos = pos;
    e->old_len = old_len;
    e->new_len = new_len;
    e->cursor_before = cursor_before;
    e->cursor_after = cursor_after;
    if (old_len > UNDO_DATA) old_len = UNDO_DATA;
    if (old_data && old_len) memcpy(e->data, old_data, old_len);
    undo_applied = undo_count;
    (void)mergeable;
}

static void insert_bytes(const unsigned char *bytes, size_t count)
{
    if (text_len + count > MAX_TEXT) {
        set_status("Buffer full");
        return;
    }
    if (ed.cursor > text_len) ed.cursor = text_len;
    size_t pos = ed.cursor;
    size_t before = pos;
    memmove(text + pos + count, text + pos, text_len - pos);
    memcpy(text + pos, bytes, count);
    text_len += count;
    ed.cursor += count;
    ed.dirty = 1;
    ed.status_len = 0;
    /* Данные вставки сохраняем в undo-записи (не длиннее UNDO_DATA):
       этого достаточно для посимвольного редактирования и redo. */
    undo_push(1, pos, bytes, count > UNDO_DATA ? UNDO_DATA : count, count,
              before, ed.cursor, 1);
}

static void delete_range(size_t pos, size_t count)
{
    if (pos > text_len) pos = text_len;
    if (count > text_len - pos) count = text_len - pos;
    if (count == 0) return;
    size_t before = ed.cursor;
    unsigned char old[UNDO_DATA];
    size_t saved = count > UNDO_DATA ? UNDO_DATA : count;
    memcpy(old, text + pos, saved);
    memmove(text + pos, text + pos + count, text_len - pos - count);
    text_len -= count;
    if (ed.cursor > pos + count) ed.cursor -= count;
    else if (ed.cursor > pos) ed.cursor = pos;
    ed.dirty = 1;
    ed.status_len = 0;
    undo_push(2, pos, old, saved, count, before, ed.cursor, 1);
}

static void undo_action(void)
{
    if (undo_applied <= 0) return;
    int idx = (undo_head + undo_applied - 1) % UNDO_ENTRIES;
    struct undo_entry *e = &undo_entries[idx];
    if (e->kind == 1) {
        /* Отменяем вставку: удаляем new_len. */
        size_t n = e->new_len;
        if (e->pos + n <= text_len) {
            memmove(text + e->pos, text + e->pos + n, text_len - e->pos - n);
            text_len -= n;
        }
        ed.cursor = e->cursor_before;
    } else if (e->kind == 2) {
        /* Отменяем удаление: возвращаем old_len. */
        size_t n = e->old_len;
        if (text_len + n <= MAX_TEXT) {
            memmove(text + e->pos + n, text + e->pos, text_len - e->pos);
            memcpy(text + e->pos, e->data, n);
            text_len += n;
        }
        ed.cursor = e->cursor_before;
    } else {
        /* Отменяем замену: возвращаем старый фрагмент. */
        size_t old_n = e->old_len;
        size_t new_n = e->new_len;
        if (e->pos + new_n <= text_len && old_n <= UNDO_DATA) {
            memmove(text + e->pos + old_n, text + e->pos + new_n,
                    text_len - e->pos - new_n);
            memcpy(text + e->pos, e->data, old_n);
            text_len = text_len - new_n + old_n;
        }
        ed.cursor = e->cursor_before;
    }
    ed.dirty = 1;
    undo_applied--;
    undo_merge = 0;
}

static void redo_action(void)
{
    if (undo_applied >= undo_count) return;
    int idx = (undo_head + undo_applied) % UNDO_ENTRIES;
    struct undo_entry *e = &undo_entries[idx];
    if (e->kind == 1) {
        size_t n = e->new_len;
        if (n <= UNDO_DATA && text_len + n <= MAX_TEXT) {
            memmove(text + e->pos + n, text + e->pos, text_len - e->pos);
            memcpy(text + e->pos, e->data, n);
            text_len += n;
        }
    } else if (e->kind == 2) {
        size_t n = e->old_len;
        if (e->pos + n <= text_len) {
            memmove(text + e->pos, text + e->pos + n, text_len - e->pos - n);
            text_len -= n;
        }
    } else {
        /* Повтор замены: old_len -> new_len, данные замены не сохранены;
           повторяем только при равной длине. */
        if (e->old_len == e->new_len) {
            memcpy(text + e->pos, e->data, e->old_len);
        }
    }
    ed.cursor = e->cursor_after;
    ed.dirty = 1;
    undo_applied++;
    undo_merge = 0;
}

static void move_up(void)
{
    size_t start = line_start(ed.cursor);
    if (start == 0) return;
    size_t col = ed.cursor - start;
    size_t prev_end = start - 1;
    size_t prev_start = line_start(prev_end);
    size_t prev_len = prev_end - prev_start;
    ed.cursor = prev_start + (col < prev_len ? col : prev_len);
}

static void move_down(void)
{
    size_t start = line_start(ed.cursor);
    size_t end = line_end(ed.cursor);
    if (end >= text_len) return;
    size_t col = ed.cursor - start;
    size_t next_start = end + 1;
    size_t next_end = line_end(next_start);
    size_t next_len = next_end - next_start;
    ed.cursor = next_start + (col < next_len ? col : next_len);
}

static void cut_line(void)
{
    size_t start = line_start(ed.cursor);
    size_t end = line_end(ed.cursor);
    if (end < text_len) end++;
    size_t n = end - start;
    if (n > CUT_CAPACITY) n = CUT_CAPACITY;
    memcpy(cut_buffer, text + start, n);
    cut_len = n;
    delete_range(start, n);
}

static void paste_cut(void)
{
    if (cut_len > 0) insert_bytes(cut_buffer, cut_len);
}

static size_t find_at(const unsigned char *needle, size_t needle_len, size_t from)
{
    if (needle_len == 0 || needle_len > text_len) return (size_t)-1;
    for (size_t i = from; i + needle_len <= text_len; i++) {
        if (memcmp(text + i, needle, needle_len) == 0) return i;
    }
    return (size_t)-1;
}

static size_t search_from(size_t from, int *wrapped)
{
    *wrapped = 0;
    if (from > text_len) from = text_len;
    size_t found = find_at(ed.find, ed.find_len, from);
    if (found == (size_t)-1 && from > 0) {
        found = find_at(ed.find, ed.find_len, 0);
        if (found != (size_t)-1) *wrapped = 1;
    }
    return found;
}

static void report_replaced(void)
{
    char buf[64];
    size_t n = 0;
    memcpy(buf + n, "Replaced: ", 10); n += 10;
    char digits[16]; int dn = 0;
    unsigned int v = ed.replaced;
    if (v == 0) digits[dn++] = '0';
    while (v > 0) { digits[dn++] = (char)('0' + v % 10); v /= 10; }
    while (dn > 0) buf[n++] = digits[--dn];
    buf[n] = 0;
    set_status(buf);
    ed.replaced = 0;
}

static int replace_at(size_t pos)
{
    if (pos + ed.find_len > text_len) return 0;
    if (text_len - ed.find_len + ed.replace_len > MAX_TEXT) {
        set_status("Buffer full");
        return 0;
    }
    unsigned char old[UNDO_DATA];
    size_t saved = ed.find_len > UNDO_DATA ? UNDO_DATA : ed.find_len;
    memcpy(old, text + pos, saved);
    size_t before = ed.cursor;
    memmove(text + pos + ed.replace_len, text + pos + ed.find_len,
            text_len - pos - ed.find_len);
    memcpy(text + pos, ed.replace, ed.replace_len);
    text_len = text_len - ed.find_len + ed.replace_len;
    ed.cursor = pos + ed.replace_len;
    ed.dirty = 1;
    undo_push(3, pos, old, saved, ed.replace_len, before, ed.cursor, 0);
    return 1;
}

static void replace_next(int accept)
{
    size_t pos = ed.match_pos;
    if (pos + ed.find_len > text_len) {
        ed.mode = M_EDIT;
        set_status("Not found");
        return;
    }
    size_t from;
    if (accept) {
        if (replace_at(pos)) ed.replaced++;
        from = pos + ed.replace_len;
    } else {
        from = pos + ed.find_len;
    }
    if (from > text_len) from = text_len;
    int wrapped = 0;
    size_t next = search_from(from, &wrapped);
    if (next != (size_t)-1) {
        ed.match_pos = next;
        ed.cursor = next;
    } else {
        ed.mode = M_EDIT;
        ed.cursor = from;
        report_replaced();
    }
}

static void replace_all(void)
{
    size_t pos = 0;
    unsigned int count = 0;
    while (pos <= text_len) {
        size_t found = find_at(ed.find, ed.find_len, pos);
        if (found == (size_t)-1) break;
        if (!replace_at(found)) break;
        count++;
        pos = found + ed.replace_len;
        if (pos > text_len) break;
    }
    ed.replaced += count;
    ed.mode = M_EDIT;
    ed.cursor = pos > text_len ? text_len : pos;
    report_replaced();
}

static void cursor_screen(size_t *out_row, size_t *out_col)
{
    size_t from = ed.top > text_len ? text_len : ed.top;
    size_t to = ed.cursor > text_len ? text_len : ed.cursor;
    size_t row = 0, col = 0;
    if (to >= from) {
        for (size_t pos = from; pos < to; pos++) {
            if (text[pos] == '\n') { row++; col = 0; }
            else {
                if (col == (size_t)width()) { row++; col = 0; }
                col++;
            }
        }
    }
    if (col == (size_t)width()) col = (size_t)width() - 1;
    *out_row = row;
    *out_col = col;
}

static size_t visual_row_start(size_t target)
{
    if (target > text_len) target = text_len;
    size_t row_start = 0, col = 0;
    size_t pos = 0;
    while (pos < target) {
        if (text[pos] == '\n') { pos++; row_start = pos; col = 0; }
        else {
            if (col == (size_t)width()) { row_start = pos; col = 0; }
            pos++; col++;
        }
    }
    return row_start;
}

static size_t next_row_start(size_t offset)
{
    size_t pos = offset > text_len ? text_len : offset;
    size_t col = 0;
    while (pos < text_len) {
        if (text[pos] == '\n') return pos + 1;
        pos++;
        col++;
        if (col == (size_t)width()) {
            if (pos < text_len && text[pos] == '\n') return pos + 1;
            return pos;
        }
    }
    return text_len;
}

static void ensure_visible(void)
{
    if (ed.cursor > text_len) ed.cursor = text_len;
    if (ed.top > text_len) ed.top = text_len;
    if (ed.cursor < ed.top) ed.top = visual_row_start(ed.cursor);
    for (int guard = 0; guard < MAX_TEXT; guard++) {
        size_t row, col;
        cursor_screen(&row, &col);
        if (row < (size_t)text_rows()) break;
        size_t next = next_row_start(ed.top);
        if (next <= ed.top) { ed.top = ed.cursor; break; }
        ed.top = next;
    }
}

static void render_row(int row, const unsigned char *data, size_t len)
{
    char seq[32];
    /* ESC[row;1H */
    seq[0] = 27; seq[1] = '['; int n = 2;
    char digits[16]; int dn = 0; int v = row + 1;
    if (v == 0) digits[dn++] = '0';
    while (v > 0) { digits[dn++] = (char)('0' + v % 10); v /= 10; }
    while (dn > 0) seq[n++] = digits[--dn];
    seq[n++] = ';'; seq[n++] = '1'; seq[n++] = 'H';
    write_all(seq, (size_t)n);
    if (len > (size_t)width()) len = (size_t)width();
    if (len > 0) write_all(data, len);
    write_str("\x1b[K");
}

static void render(void)
{
    unsigned char line[512];
    char title[640];
    size_t tl = 0;
    const char *prefix = "  tedit  ";
    size_t pl = strlen(prefix);
    memcpy(title, prefix, pl); tl = pl;
    size_t nl = strlen(current_name);
    if (nl > 400) nl = 400;
    memcpy(title + tl, current_name, nl); tl += nl;
    if (ed.new_file) { memcpy(title + tl, "  [New]", 7); tl += 7; }
    if (ed.dirty) { memcpy(title + tl, "  [Modified]", 13); tl += 13; }
    if (tl > (size_t)width()) tl = (size_t)width();
    render_row(0, (unsigned char *)title, tl);

    size_t pos = ed.top > text_len ? text_len : ed.top;
    for (int screen_row = 0; screen_row < text_rows(); screen_row++) {
        size_t col = 0;
        while (col < (size_t)width() && pos < text_len && text[pos] != '\n') {
            unsigned char c = text[pos];
            if (c == '\t') line[col] = ' ';
            else if (c >= 0x20 && c != 0x7f) line[col] = c;
            else line[col] = '.';
            pos++; col++;
        }
        render_row(1 + screen_row, line, col);
        if (pos < text_len && text[pos] == '\n') pos++;
    }

    unsigned char status[512];
    size_t sl = 0;
    if (ed.mode == M_SEARCH || ed.mode == M_REPLACE_SEARCH ||
        ed.mode == M_REPLACE_WITH || ed.mode == M_REPLACE_CONFIRM) {
        const char *label;
        if (ed.mode == M_REPLACE_CONFIRM) {
            label = "Replace? Y=yes N=no A=all Esc=cancel";
            sl = strlen(label); memcpy(status, label, sl);
        } else {
            if (ed.mode == M_SEARCH) label = "Find: ";
            else if (ed.mode == M_REPLACE_SEARCH) label = "Replace - find: ";
            else label = "Replace with: ";
            sl = strlen(label); memcpy(status, label, sl);
            size_t cp = ed.prompt_len;
            if (sl + cp > sizeof(status)) cp = sizeof(status) - sl;
            memcpy(status + sl, ed.prompt, cp); sl += cp;
        }
    } else if (ed.status_len > 0) {
        sl = ed.status_len;
        if (sl > sizeof(status)) sl = sizeof(status);
        memcpy(status, ed.status, sl);
    } else {
        status[sl++] = ' ';
        size_t name_len = strlen(current_name);
        if (name_len > 30) name_len = 30;
        memcpy(status + sl, current_name, name_len); sl += name_len;
        const char *ln = "  Ln ";
        memcpy(status + sl, ln, 5); sl += 5;
        size_t lnum = line_number(ed.cursor) + 1;
        char tmp[16]; int tn = 0;
        if (lnum == 0) tmp[tn++] = '0';
        while (lnum > 0) { tmp[tn++] = (char)('0' + lnum % 10); lnum /= 10; }
        while (tn > 0) status[sl++] = (unsigned char)tmp[--tn];
        status[sl++] = '/';
        lnum = line_number(text_len) + 1; tn = 0;
        if (lnum == 0) tmp[tn++] = '0';
        while (lnum > 0) { tmp[tn++] = (char)('0' + lnum % 10); lnum /= 10; }
        while (tn > 0) status[sl++] = (unsigned char)tmp[--tn];
        const char *cl = ", Col ";
        memcpy(status + sl, cl, 7); sl += 7;
        lnum = ed.cursor - line_start(ed.cursor) + 1; tn = 0;
        if (lnum == 0) tmp[tn++] = '0';
        while (lnum > 0) { tmp[tn++] = (char)('0' + lnum % 10); lnum /= 10; }
        while (tn > 0) status[sl++] = (unsigned char)tmp[--tn];
        if (ed.dirty) { memcpy(status + sl, "  [Modified]", 13); sl += 13; }
        if (ed.truncated) { memcpy(status + sl, "  [Truncated]", 14); sl += 14; }
    }
    if (sl > (size_t)width()) sl = (size_t)width();
    render_row(status_row(), status, sl);

    const char *help;
    if (ed.mode == M_REPLACE_CONFIRM)
        help = "Y=yes  N=no  A=all  Esc=cancel";
    else if (ed.mode == M_SEARCH || ed.mode == M_REPLACE_SEARCH ||
             ed.mode == M_REPLACE_WITH)
        help = "Enter=accept  Esc=cancel  Backspace=erase";
    else
        help = "^O Save  ^X Exit  ^K Cut  ^U Paste  ^Z Undo  ^Y Redo  ^F Find  ^R Replace  ^G Help";
    render_row(help_row(), (const unsigned char *)help, strlen(help));

    /* Показываем курсор в нужной позиции. */
    char seq[32]; int n = 0;
    seq[n++] = 27; seq[n++] = '[';
    int row, col;
    if (ed.mode == M_SEARCH || ed.mode == M_REPLACE_SEARCH ||
        ed.mode == M_REPLACE_WITH) {
        int label_len = ed.mode == M_SEARCH ? 6 :
                        ed.mode == M_REPLACE_SEARCH ? 16 : 14;
        row = status_row() + 1;
        col = label_len + (int)ed.prompt_len + 1;
        if (col > width()) col = width();
    } else {
        size_t r, c;
        cursor_screen(&r, &c);
        if (r >= (size_t)text_rows()) r = (size_t)text_rows() - 1;
        row = 1 + (int)r + 1;
        col = (int)c + 1;
    }
    char digits[16]; int dn = 0;
    if (row == 0) digits[dn++] = '0';
    while (row > 0) { digits[dn++] = (char)('0' + row % 10); row /= 10; }
    while (dn > 0) seq[n++] = digits[--dn];
    seq[n++] = ';';
    dn = 0;
    if (col == 0) digits[dn++] = '0';
    while (col > 0) { digits[dn++] = (char)('0' + col % 10); col /= 10; }
    while (dn > 0) seq[n++] = digits[--dn];
    seq[n++] = 'H';
    write_all(seq, (size_t)n);
}

static struct key read_key(void)
{
    unsigned char c;
    ssize_t n;
    for (;;) {
        n = read(STDIN_FILENO, &c, 1);
        if (n > 0) break;
        if (n < 0 && errno == EINTR) continue;
        return (struct key){ K_NONE, 0 };
    }
    struct key k = { K_CHAR, c };
    if (c == '\r' || c == '\n') { k.kind = K_ENTER; return k; }
    if (c == 127 || c == 8) { k.kind = K_BACKSPACE; return k; }
    if (c == '\t') { k.kind = K_TAB; return k; }
    if (c == 27) {
        unsigned char seq[8];
        size_t len = 0;
        struct termios tmp = saved_termios;
        /* Кратко ждём остаток escape-последовательности. */
        for (int tries = 0; tries < 20 && len < sizeof(seq); tries++) {
            ssize_t r = read(STDIN_FILENO, &seq[len], 1);
            if (r == 1) { len++; if (len >= 2 && seq[len - 1] >= 'A' && seq[len - 1] <= '~') break; }
            else break;
        }
        (void)tmp;
        if (len == 0) return (struct key){ K_ESCAPE, 0 };
        if (len >= 2 && seq[0] == '[') {
            unsigned char last = seq[len - 1];
            if (last == 'A') return (struct key){ K_UP, 0 };
            if (last == 'B') return (struct key){ K_DOWN, 0 };
            if (last == 'C') return (struct key){ K_RIGHT, 0 };
            if (last == 'D') return (struct key){ K_LEFT, 0 };
            if (last == 'H') return (struct key){ K_HOME, 0 };
            if (last == 'F') return (struct key){ K_END, 0 };
            if (last == '~' && len >= 3) {
                int num = 0;
                for (size_t i = 1; i + 1 < len; i++) {
                    if (seq[i] >= '0' && seq[i] <= '9') num = num * 10 + (seq[i] - '0');
                }
                if (num == 3) return (struct key){ K_DELETE, 0 };
                if (num == 1 || num == 7) return (struct key){ K_HOME, 0 };
                if (num == 4 || num == 8) return (struct key){ K_END, 0 };
                if (num == 5) return (struct key){ K_PGUP, 0 };
                if (num == 6) return (struct key){ K_PGDN, 0 };
            }
        }
        if (len >= 2 && seq[0] == 'O') {
            if (seq[1] == 'H') return (struct key){ K_HOME, 0 };
            if (seq[1] == 'F') return (struct key){ K_END, 0 };
        }
        return (struct key){ K_ESCAPE, 0 };
    }
    if (c < 32) {
        k.kind = K_CTRL;
        /* Ctrl+A..Ctrl+Z хранятся как буквы для сравнения в switch. */
        k.ch = (c >= 1 && c <= 26) ? (unsigned char)(c - 1 + 'a') : c;
        return k;
    }
    return k;
}

static void restore_terminal(void)
{
    if (raw_active) {
        tcsetattr(STDIN_FILENO, TCSANOW, &saved_termios);
        raw_active = 0;
    }
    write_str("\x1b[?25h\x1b[2J\x1b[H");
}

static int run_editor(void)
{
    memset(&ed, 0, sizeof(ed));
    if (load_file() != 0) {
        fprintf(stderr, "tedit: %s: %s\n", current_name, strerror(errno));
        return 1;
    }
    undo_reset();
    if (ed.truncated) set_status("File truncated to 65536 bytes");

    if (tcgetattr(STDIN_FILENO, &saved_termios) == 0) {
        struct termios raw = saved_termios;
        raw.c_lflag &= ~(tcflag_t)(ICANON | ECHO | ISIG | IEXTEN);
        raw.c_iflag &= ~(tcflag_t)(ICRNL | IXON);
        raw.c_oflag |= OPOST;
        raw.c_cc[VMIN] = 0;
        raw.c_cc[VTIME] = 1;
        if (tcsetattr(STDIN_FILENO, TCSANOW, &raw) == 0) raw_active = 1;
    }
    struct winsize ws;
    if (ioctl(STDIN_FILENO, TIOCGWINSZ, &ws) == 0 &&
        ws.ws_row >= 5 && ws.ws_col >= 20) {
        term_rows = ws.ws_row;
        term_cols = ws.ws_col;
    } else {
        term_rows = 25;
        term_cols = 80;
    }
    write_str("\x1b[2J\x1b[?25l");
    render();

    for (;;) {
        ensure_visible();
        struct key key = read_key();
        if (key.kind == K_NONE) continue;

        if (ed.mode == M_CONFIRM_EXIT) {
            if (key.kind == K_CHAR && (key.ch == 'y' || key.ch == 'Y')) {
                if (save_file() == 0) { restore_terminal(); return 0; }
                ed.mode = M_EDIT;
                set_status("Save failed");
            } else if (key.kind == K_CHAR && (key.ch == 'n' || key.ch == 'N')) {
                restore_terminal();
                return 0;
            } else if (key.kind == K_ESCAPE ||
                       (key.kind == K_CTRL && key.ch == 'c')) {
                ed.mode = M_EDIT;
                ed.status_len = 0;
            }
            render();
            continue;
        }

        if (ed.mode != M_EDIT) {
            if (ed.mode == M_REPLACE_CONFIRM) {
                if (key.kind == K_CHAR && (key.ch == 'y' || key.ch == 'Y')) replace_next(1);
                else if (key.kind == K_CHAR && (key.ch == 'n' || key.ch == 'N')) replace_next(0);
                else if (key.kind == K_CHAR && (key.ch == 'a' || key.ch == 'A')) replace_all();
                else if (key.kind == K_ESCAPE || (key.kind == K_CTRL && key.ch == 'c')) {
                    ed.mode = M_EDIT; ed.status_len = 0;
                }
            } else if (key.kind == K_CHAR && key.ch >= 0x20) {
                if (ed.prompt_len < QUERY_CAPACITY) ed.prompt[ed.prompt_len++] = key.ch;
            } else if (key.kind == K_BACKSPACE) {
                if (ed.prompt_len > 0) ed.prompt_len--;
            } else if (key.kind == K_ENTER) {
                if (ed.mode == M_SEARCH) {
                    if (ed.prompt_len == 0) set_status("Empty search string");
                    else {
                        ed.find_len = ed.prompt_len;
                        memcpy(ed.find, ed.prompt, ed.find_len);
                        int wrapped = 0;
                        size_t found = search_from(ed.cursor, &wrapped);
                        if (found != (size_t)-1) {
                            ed.cursor = found;
                            ed.mode = M_EDIT;
                            if (wrapped) set_status("Search wrapped");
                            else ed.status_len = 0;
                        } else {
                            ed.mode = M_EDIT;
                            set_status("Not found");
                        }
                    }
                } else if (ed.mode == M_REPLACE_SEARCH) {
                    if (ed.prompt_len == 0) set_status("Empty search string");
                    else {
                        ed.find_len = ed.prompt_len;
                        memcpy(ed.find, ed.prompt, ed.find_len);
                        ed.prompt_len = 0;
                        ed.mode = M_REPLACE_WITH;
                        ed.status_len = 0;
                    }
                } else if (ed.mode == M_REPLACE_WITH) {
                    ed.replace_len = ed.prompt_len;
                    memcpy(ed.replace, ed.prompt, ed.replace_len);
                    ed.prompt_len = 0;
                    ed.replaced = 0;
                    int wrapped = 0;
                    size_t found = search_from(ed.cursor, &wrapped);
                    if (found != (size_t)-1) {
                        ed.match_pos = found;
                        ed.cursor = found;
                        ed.mode = M_REPLACE_CONFIRM;
                        if (wrapped) set_status("Search wrapped");
                        else ed.status_len = 0;
                    } else {
                        ed.mode = M_EDIT;
                        set_status("Not found");
                    }
                }
            } else if (key.kind == K_ESCAPE ||
                       (key.kind == K_CTRL && key.ch == 'c')) {
                ed.mode = M_EDIT;
                ed.status_len = 0;
            }
            render();
            continue;
        }

        switch (key.kind) {
        case K_CHAR: {
            unsigned char ch = key.ch;
            ed.status_len = 0;
            insert_bytes(&ch, 1);
            break;
        }
        case K_ENTER:
            ed.status_len = 0;
            insert_bytes((const unsigned char *)"\n", 1);
            break;
        case K_TAB:
            ed.status_len = 0;
            insert_bytes((const unsigned char *)"    ", 4);
            break;
        case K_BACKSPACE:
            if (ed.cursor > 0) delete_range(ed.cursor - 1, 1);
            break;
        case K_DELETE:
            delete_range(ed.cursor, 1);
            break;
        case K_LEFT:
            if (ed.cursor > 0) ed.cursor--;
            ed.status_len = 0;
            break;
        case K_RIGHT:
            if (ed.cursor < text_len) ed.cursor++;
            ed.status_len = 0;
            break;
        case K_UP:
            move_up(); ed.status_len = 0; break;
        case K_DOWN:
            move_down(); ed.status_len = 0; break;
        case K_HOME:
            ed.cursor = line_start(ed.cursor); ed.status_len = 0; break;
        case K_END:
            ed.cursor = line_end(ed.cursor); ed.status_len = 0; break;
        case K_PGUP:
            for (int i = 0; i < text_rows() - 1; i++) move_up();
            ed.status_len = 0; break;
        case K_PGDN:
            for (int i = 0; i < text_rows() - 1; i++) move_down();
            ed.status_len = 0; break;
        case K_CTRL:
            switch (key.ch) {
            case 'o': case 's':
                undo_break();
                if (save_file() != 0) set_status("Save failed");
                break;
            case 'z': undo_action(); break;
            case 'y': redo_action(); break;
            case 'f': ed.mode = M_SEARCH; ed.prompt_len = 0; ed.status_len = 0; undo_break(); break;
            case 'r': ed.mode = M_REPLACE_SEARCH; ed.prompt_len = 0; ed.status_len = 0; undo_break(); break;
            case 'x':
                if (ed.dirty) {
                    ed.mode = M_CONFIRM_EXIT;
                    set_status("Save modified buffer? Y=yes N=no ^C=cancel");
                } else {
                    restore_terminal();
                    return 0;
                }
                break;
            case 'k': cut_line(); break;
            case 'u': paste_cut(); break;
            case 'g': set_status("^O save  ^X exit  ^K cut  ^U paste  ^Z undo  ^Y redo  ^F find  ^R replace"); break;
            case 'c': ed.status_len = 0; break;
            default: break;
            }
            break;
        case K_ESCAPE:
            ed.status_len = 0;
            break;
        default:
            break;
        }
        render();
    }
}

int main(int argc, char **argv)
{
    if (argc < 2 || argv[1][0] == '\0') {
        fprintf(stderr, "tedit: usage: tedit <file>\n");
        return 1;
    }
    if (strlen(argv[1]) >= sizeof(current_name)) {
        fprintf(stderr, "tedit: path is too long\n");
        return 1;
    }
    strcpy(current_name, argv[1]);
    return run_editor();
}
