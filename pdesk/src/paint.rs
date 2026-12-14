// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Paint — простая растровая рисовалка в духе MS Paint.
//!
//! Холст хранится как RGB565 (`image::Surface`) и выделяется из арены
//! платформы при первом открытии окна, поэтому [`Desktop`] остаётся
//! компактным и не переполняет стек ядра.
//!
//! Поддерживаются инструменты кисть, ластик, линия, прямоугольник,
//! эллипс и заливка. Под 16 цветными образцами находится градиентное
//! поле: клик выбирает цвет, ПКМ по образцу заменяет его выбранным.
//! Картинки открываются в BMP и PNG, сохраняются в BMP
//! (24 бита) и PNG (truecolor, без сжатия). Ctrl+O — открыть, Ctrl+S —
//! сохранить/сохранить как, правая кнопка — пипетка.
//!
//! [`Desktop`]: crate::Desktop

use crate::image::{self, Scale, Surface};
use crate::locale::{tr, Text};
use crate::window::Rect;
use crate::{Key, Platform};

/// Максимальный размер холста (и окна по умолчанию).
const MAX_CANVAS_W: usize = 600;
const MAX_CANVAS_H: usize = 400;

/// Высота панели инструментов.
const TOOLBAR_HEIGHT: i32 = 36;
/// Число заменяемых цветов в палитре.
const PALETTE_LEN: usize = 16;
/// Шаг и размер образца в строке палитры.
const SWATCH_STEP: i32 = 26;
const SWATCH_SIZE: i32 = 22;
/// Сторона градиентного поля выбора цвета.
const GRADIENT_SIZE: usize = 160;
/// Яркость градиентного поля (HSL): средняя, как на цветовом круге.
const GRADIENT_LIGHTNESS: u8 = 128;
/// Высота палитры: ряд образцов, градиентное поле и отступы.
const PALETTE_HEIGHT: i32 =
    5 + SWATCH_SIZE + 8 + GRADIENT_SIZE as i32 + 6;
/// Высота строки подсказки.
const STATUS_HEIGHT: i32 = 18;

/// Размер содержимого окна Paint.
pub const CONTENT_WIDTH: i32 = MAX_CANVAS_W as i32;
pub const CONTENT_HEIGHT: i32 =
    TOOLBAR_HEIGHT + MAX_CANVAS_H as i32 + PALETTE_HEIGHT + STATUS_HEIGHT;

const PANEL_COLOR: u32 = 0x00161c22;
const PANEL_BORDER: u32 = 0x005a6a7a;
const BUTTON_COLOR: u32 = 0x00202830;
const BUTTON_HOVER: u32 = 0x00304458;
const SELECTED_COLOR: u32 = 0x0038a0e0;
const TEXT_COLOR: u32 = 0x00d0d0d0;
const WHITE: u16 = 0xffff;

/// Палитра из 16 цветов (0x00RRGGBB). Любой образец можно заменить
/// цветом, выбранным на градиентном поле или пипеткой.
const BASIC_COLORS: [u32; 16] = [
    0x00000000, // чёрный
    0x00ffffff, // белый
    0x00808080, // серый
    0x00c0c0c0, // светло-серый
    0x00800000, // тёмно-красный
    0x00ff0000, // красный
    0x00ff8000, // оранжевый
    0x00ffff00, // жёлтый
    0x00008000, // тёмно-зелёный
    0x0000ff00, // зелёный
    0x00008080, // бирюзовый
    0x00000080, // тёмно-синий
    0x000000ff, // синий
    0x00800080, // фиолетовый
    0x00ff00ff, // розовый
    0x00804000, // коричневый
];

/// Палитра из 16 цветов, которые можно заменять через градиентное поле.

const PATH_CAPACITY: usize = 256;

/// Ширина строки 24-битного BMP/PNG с выравниванием до 4 байт.
const SAVE_STRIDE: usize = (MAX_CANVAS_W * 3 + 3) & !3;
/// Буфер под файл картинки: 24-битный BMP или PNG без сжатия.
///
/// PNG без сжатия чуть больше BMP: сигнатура, IHDR, по 5 байт заголовка
/// stored-блока на строку, фильтр строки, adler32, IDAT и IEND.
const SAVE_CAPACITY: usize = 63 + MAX_CANVAS_H * (5 + 1 + SAVE_STRIDE) + 64;

/// Инструмент рисования.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Brush,
    Eraser,
    Line,
    Rectangle,
    Ellipse,
    Fill,
}

impl Tool {
    fn name(self) -> &'static [u8] {
        match self {
            Tool::Brush => tr(Text::PaintBrush),
            Tool::Eraser => tr(Text::PaintEraser),
            Tool::Line => tr(Text::PaintLine),
            Tool::Rectangle => tr(Text::PaintRect),
            Tool::Ellipse => tr(Text::PaintEllipse),
            Tool::Fill => tr(Text::PaintFill),
        }
    }
}

/// Что делать после клика.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClickOutcome {
    /// Клик не относится к Paint.
    Ignored,
    /// Изменились настройки: нужна перерисовка.
    Redraw,
    /// Начат штрих: оболочка должна передавать движения мыши.
    StrokeStarted,
}

/// Начало и конец фигуры для предпросмотра.
#[derive(Clone, Copy)]
struct Shape {
    start: (i32, i32),
    end: (i32, i32),
}

/// Тип диалога ввода пути.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Open,
    Save,
}

/// Модальный диалог открытия/сохранения.
struct Dialog {
    kind: DialogKind,
    text: [u8; PATH_CAPACITY],
    length: usize,
}

/// Состояние рисовалки.
pub struct Paint {
    /// Холст: RGB565, размер может быть меньше максимального после открытия.
    canvas: Option<Surface>,
    /// Память под холст выделить не удалось.
    no_memory: bool,
    tool: Tool,
    /// Индекс цвета в палитре.
    color: usize,
    /// Толщина кисти: 1, 2, 4 или 8.
    brush: i32,
    /// Последняя точка штриха кисти/ластика.
    last: Option<(i32, i32)>,
    /// Предпросмотр фигуры.
    shape: Option<Shape>,
    /// Последнее сообщение (текст, успех).
    status: Option<(&'static [u8], bool)>,
    /// Текущий файл.
    path: [u8; PATH_CAPACITY],
    path_len: usize,
    /// Открытый диалог пути.
    dialog: Option<Dialog>,
    /// Переиспользуемый буфер для сохранения BMP/PNG.
    save_buffer: Option<&'static mut [u8]>,
    /// Свободная палитра: 16 заменяемых цветов 0x00RRGGBB.
    palette: [u32; PALETTE_LEN],
    /// Цвет, выбранный на градиентном поле или пипеткой.
    custom_color: Option<u32>,
    /// Тон и насыщенность последнего выбора на поле (для маркера).
    marker: Option<(f32, u8)>,
    /// Указатель сейчас тянет цвет на градиентном поле.
    gradient_drag: bool,
    /// Кэш градиентного поля (RGB565).
    gradient: Option<Surface>,
}

impl Paint {
    pub fn new() -> Self {
        Self {
            canvas: None,
            no_memory: false,
            tool: Tool::Brush,
            color: 0,
            brush: 2,
            last: None,
            shape: None,
            status: None,
            path: [0; PATH_CAPACITY],
            path_len: 0,
            dialog: None,
            save_buffer: None,
            palette: BASIC_COLORS,
            custom_color: None,
            marker: None,
            gradient_drag: false,
            gradient: None,
        }
    }

    /// Сбрасывает холст и настройки (при закрытии окна).
    pub fn reset(&mut self) {
        if let Some(canvas) = self.canvas.as_mut() {
            // После открытия картинки холст мог уменьшиться.
            canvas.resize(MAX_CANVAS_W as u32, MAX_CANVAS_H as u32);

            if let Some(pixels) = canvas_pixels(canvas) {
                pixels.fill(WHITE);
            }
        }

        self.tool = Tool::Brush;
        self.color = 0;
        self.brush = 2;
        self.last = None;
        self.shape = None;
        self.status = None;
        self.path_len = 0;
        self.dialog = None;
        self.custom_color = None;
        self.marker = None;
        self.gradient_drag = false;
        // Палитра остаётся: пользователь мог заменить её цвета.
    }

    /// Активен ли штрих, который нужно продолжать при движении мыши.
    pub fn stroke_active(&self) -> bool {
        self.last.is_some() || self.shape.is_some() || self.gradient_drag
    }

    /// Отменяет незавершённый штрих (например, при отпускании кнопки).
    pub fn cancel_stroke(&mut self) {
        self.last = None;
        self.shape = None;
    }

    /// Выделяет холст при первом обращении.
    fn ensure_canvas(&mut self, platform: &mut dyn Platform) {
        if self.canvas.is_some() || self.no_memory {
            return;
        }

        match Surface::allocate(platform, MAX_CANVAS_W as u32, MAX_CANVAS_H as u32) {
            Some(mut surface) => {
                if let Some(pixels) = canvas_pixels(&mut surface) {
                    pixels.fill(WHITE);
                }
                self.canvas = Some(surface);
            }
            None => self.no_memory = true,
        }
    }

    fn ensure_save_buffer(&mut self, platform: &mut dyn Platform) -> bool {
        if self.save_buffer.is_none() {
            self.save_buffer = platform.allocate_buffer(SAVE_CAPACITY);
        }

        self.save_buffer.is_some()
    }

    fn canvas_size(&self) -> (i32, i32) {
        match self.canvas.as_ref() {
            Some(canvas) => (canvas.width as i32, canvas.height as i32),
            None => (MAX_CANVAS_W as i32, MAX_CANVAS_H as i32),
        }
    }

    /// Прямоугольник холста внутри содержимого окна.
    ///
    /// На маленьких экранах (800x600) окно получается ниже холста,
    /// поэтому показываем только поместившуюся часть, но палитру и
    /// подсказку всегда оставляем на виду.
    fn canvas_rect(&self, area: Rect) -> Rect {
        let available =
            (area.height - TOOLBAR_HEIGHT - PALETTE_HEIGHT - STATUS_HEIGHT).max(1);
        let (width, height) = self.canvas_size();

        Rect {
            x: area.x + (area.width - width).max(0) / 2,
            y: area.y + TOOLBAR_HEIGHT,
            width,
            height: height.min(available),
        }
    }

    fn palette_y(&self, area: Rect) -> i32 {
        let rect = self.canvas_rect(area);
        rect.y + rect.height
    }

    fn status_y(&self, area: Rect) -> i32 {
        self.palette_y(area) + PALETTE_HEIGHT
    }

    /// Переводит экранные координаты в координаты холста.
    fn canvas_point(&self, area: Rect, x: i32, y: i32) -> Option<(i32, i32)> {
        let canvas = self.canvas_rect(area);

        if !canvas.contains(x, y) {
            return None;
        }

        Some((x - canvas.x, y - canvas.y))
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (width, height) = self.canvas_size();

        if x < 0 || y < 0 || x >= width || y >= height {
            return None;
        }

        Some(y as usize * width as usize + x as usize)
    }

    fn put(&mut self, x: i32, y: i32, color: u16) {
        if let Some(index) = self.index(x, y) {
            if let Some(canvas) = self.canvas.as_mut() {
                if let Some(pixels) = canvas_pixels(canvas) {
                    if let Some(pixel) = pixels.get_mut(index) {
                        *pixel = color;
                    }
                }
            }
        }
    }

    fn get(&self, x: i32, y: i32) -> Option<u16> {
        let index = self.index(x, y)?;
        self.canvas
            .as_ref()
            .and_then(|canvas| canvas.pixels().get(index).copied())
    }

    fn brush_color(&self) -> u16 {
        rgb565(self.current_color())
    }

    /// Ставит квадратный отпечаток кисти.
    fn stamp(&mut self, x: i32, y: i32, color: u16) {
        let size = self.brush.max(1);
        let left = x - (size - 1) / 2;
        let top = y - (size - 1) / 2;

        for dy in 0..size {
            for dx in 0..size {
                self.put(left + dx, top + dy, color);
            }
        }
    }

    /// Отрезок с отпечатками кисти (алгоритм Брезенхэма).
    fn stroke_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: u16) {
        let mut x = x0;
        let mut y = y0;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let step_x = if x0 < x1 { 1 } else { -1 };
        let step_y = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;

        loop {
            self.stamp(x, y, color);

            if x == x1 && y == y1 {
                break;
            }

            let twice = 2 * error;

            if twice >= dy {
                error += dy;
                x += step_x;
            }

            if twice <= dx {
                error += dx;
                y += step_y;
            }
        }
    }

    /// Контур прямоугольника толщиной кисти.
    fn outline_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: u16) {
        let left = x0.min(x1);
        let right = x0.max(x1);
        let top = y0.min(y1);
        let bottom = y0.max(y1);

        self.stroke_line(left, top, right, top, color);
        self.stroke_line(right, top, right, bottom, color);
        self.stroke_line(right, bottom, left, bottom, color);
        self.stroke_line(left, bottom, left, top, color);
    }

    /// Контур эллипса, вписанного в прямоугольник.
    fn outline_ellipse(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: u16) {
        let left = x0.min(x1);
        let right = x0.max(x1);
        let top = y0.min(y1);
        let bottom = y0.max(y1);
        let center_x = (left + right) as f32 / 2.0;
        let center_y = (top + bottom) as f32 / 2.0;
        let radius_x = ((right - left) as f32 / 2.0).max(1.0);
        let radius_y = ((bottom - top) as f32 / 2.0).max(1.0);
        let steps = ((radius_x.max(radius_y) * 8.0) as i32).clamp(64, 4096);
        let mut previous = (center_x as i32 + radius_x as i32, center_y as i32);

        for step in 1..=steps {
            let angle = step as f32 / steps as f32 * core::f32::consts::TAU;
            let x = center_x + radius_x * cos(angle);
            let y = center_y + radius_y * sin(angle);
            let point = (round_f32(x), round_f32(y));

            self.stroke_line(previous.0, previous.1, point.0, point.1, color);
            previous = point;
        }
    }

    /// Заливка связной области (сканлайнами, чтобы не переполнять стек).
    fn flood_fill(&mut self, x: i32, y: i32, color: u16) {
        let Some(target) = self.get(x, y) else {
            return;
        };

        if target == color {
            return;
        }

        // Каждый элемент — затравочный отрезок строки.
        const STACK: usize = 1024;
        let mut stack = [(0i16, 0i16, 0i16); STACK];
        let mut top = 0usize;
        stack[top] = (x as i16, x as i16, y as i16);
        top += 1;
        let (width, height) = self.canvas_size();

        while top > 0 {
            top -= 1;
            let (mut left, mut right, row) = stack[top];
            let row_y = row as i32;

            if row_y < 0 || row_y >= height {
                continue;
            }

            let Some(index) = self.index(left as i32, row_y) else {
                continue;
            };

            if self.canvas.as_ref().and_then(|c| c.pixels().get(index)) != Some(&target) {
                continue;
            }

            // Расширяем отрезок влево и вправо по целевым пикселям.
            while left > 0 && self.get(left as i32 - 1, row_y) == Some(target) {
                left -= 1;
            }

            while right + 1 < width as i16
                && self.get(right as i32 + 1, row_y) == Some(target)
            {
                right += 1;
            }

            for column in left..=right {
                self.put(column as i32, row_y, color);
            }

            // Ищем затравочные отрезки в строках выше и ниже.
            for next_row in [row_y - 1, row_y + 1] {
                if next_row < 0 || next_row >= height {
                    continue;
                }

                let mut column = left;

                while column <= right {
                    if self.get(column as i32, next_row) != Some(target) {
                        column += 1;
                        continue;
                    }

                    let start = column;

                    while column <= right
                        && self.get(column as i32, next_row) == Some(target)
                    {
                        column += 1;
                    }

                    if top < STACK {
                        stack[top] = (start, column - 1, next_row as i16);
                        top += 1;
                    }
                }
            }
        }
    }

    /// Обрабатывает нажатие левой кнопки.
    pub fn handle_click(
        &mut self,
        platform: &mut dyn Platform,
        area: Rect,
        x: i32,
        y: i32,
    ) -> ClickOutcome {
        self.ensure_canvas(platform);
        self.status = None;

        // Пока открыт диалог, клики по холсту не рисуют.
        if self.dialog.is_some() {
            return ClickOutcome::Redraw;
        }

        // Панель инструментов.
        for (index, tool) in TOOLS.iter().enumerate() {
            if tool_button(area, index).contains(x, y) {
                self.tool = *tool;
                self.cancel_stroke();
                return ClickOutcome::Redraw;
            }
        }

        if clear_button(area).contains(x, y) {
            if let Some(canvas) = self.canvas.as_mut() {
                if let Some(pixels) = canvas_pixels(canvas) {
                    pixels.fill(WHITE);
                }
            }
            self.cancel_stroke();
            return ClickOutcome::Redraw;
        }

        for (index, &size) in SIZES.iter().enumerate() {
            if size_button(area, index).contains(x, y) {
                self.brush = size;
                return ClickOutcome::Redraw;
            }
        }

        if open_button(area).contains(x, y) {
            self.begin_dialog(platform, DialogKind::Open);
            return ClickOutcome::Redraw;
        }

        if save_button(area).contains(x, y) {
            self.begin_dialog(platform, DialogKind::Save);
            return ClickOutcome::Redraw;
        }

        // Палитра: левый клик выбирает цвет, правый — заменяет образец.
        for index in 0..PALETTE_LEN {
            if swatch_rect(self, area, index).contains(x, y) {
                self.color = index;
                self.custom_color = None;
                self.marker = None;
                return ClickOutcome::Redraw;
            }
        }

        let gradient = gradient_rect(self, area);

        if gradient.contains(x, y) {
            self.pick_gradient(gradient, x, y);
            self.gradient_drag = true;
            return ClickOutcome::Redraw;
        }

        let Some((canvas_x, canvas_y)) = self.canvas_point(area, x, y) else {
            return ClickOutcome::Ignored;
        };

        if self.canvas.is_none() {
            return ClickOutcome::Redraw;
        }

        match self.tool {
            Tool::Brush | Tool::Eraser => {
                let color = if self.tool == Tool::Eraser {
                    WHITE
                } else {
                    self.brush_color()
                };

                self.last = Some((canvas_x, canvas_y));
                self.stamp(canvas_x, canvas_y, color);
                ClickOutcome::StrokeStarted
            }
            Tool::Fill => {
                self.flood_fill(canvas_x, canvas_y, self.brush_color());
                ClickOutcome::StrokeStarted
            }
            Tool::Line | Tool::Rectangle | Tool::Ellipse => {
                self.shape = Some(Shape {
                    start: (canvas_x, canvas_y),
                    end: (canvas_x, canvas_y),
                });
                ClickOutcome::StrokeStarted
            }
        }
    }

    /// Продолжает штрих при движении мыши с зажатой кнопкой.
    pub fn handle_drag(&mut self, area: Rect, x: i32, y: i32) -> bool {
        if self.gradient_drag {
            let gradient = gradient_rect(self, area);
            self.pick_gradient(gradient, x, y);
            return true;
        }

        let Some((canvas_x, canvas_y)) = self.canvas_point(area, x, y) else {
            return false;
        };

        if let Some((last_x, last_y)) = self.last {
            let color = if self.tool == Tool::Eraser {
                WHITE
            } else {
                self.brush_color()
            };

            self.stroke_line(last_x, last_y, canvas_x, canvas_y, color);
            self.last = Some((canvas_x, canvas_y));
            return true;
        }

        if let Some(shape) = self.shape.as_mut() {
            shape.end = (canvas_x, canvas_y);
            return true;
        }

        false
    }

    /// Завершает штрих: фигура переносится с предпросмотра на холст.
    pub fn handle_release(&mut self, area: Rect, x: i32, y: i32) {
        self.gradient_drag = false;

        if let Some(mut shape) = self.shape.take() {
            if let Some((canvas_x, canvas_y)) = self.canvas_point(area, x, y) {
                shape.end = (canvas_x, canvas_y);
            }

            let color = self.brush_color();

            match self.tool {
                Tool::Line => self.stroke_line(
                    shape.start.0,
                    shape.start.1,
                    shape.end.0,
                    shape.end.1,
                    color,
                ),
                Tool::Rectangle => self.outline_rect(
                    shape.start.0,
                    shape.start.1,
                    shape.end.0,
                    shape.end.1,
                    color,
                ),
                Tool::Ellipse => self.outline_ellipse(
                    shape.start.0,
                    shape.start.1,
                    shape.end.0,
                    shape.end.1,
                    color,
                ),
                _ => {}
            }
        }

        self.last = None;
        self.shape = None;
    }

    /// Правая кнопка: по образцу палитры заменяет его текущим цветом,
    /// по холсту берёт цвет пипеткой.
    pub fn pick_color(&mut self, area: Rect, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }

        for index in 0..PALETTE_LEN {
            if swatch_rect(self, area, index).contains(x, y) {
                self.palette[index] = self.current_color();
                self.color = index;
                self.custom_color = None;
                self.marker = None;
                return true;
            }
        }

        let Some((canvas_x, canvas_y)) = self.canvas_point(area, x, y) else {
            return false;
        };

        let Some(pixel) = self.get(canvas_x, canvas_y) else {
            return false;
        };

        self.custom_color = Some(rgb565_to_u32(pixel));
        self.marker = None;
        true
    }

    /// Открывает диалог ввода пути.
    fn begin_dialog(&mut self, platform: &mut dyn Platform, kind: DialogKind) {
        let mut text = [0u8; PATH_CAPACITY];
        let mut length = 0usize;

        if kind == DialogKind::Open {
            if self.path_len > 0 {
                length = self.path_len.min(PATH_CAPACITY);
                text[..length].copy_from_slice(&self.path[..length]);
            }
        } else if self.path_len > 0 {
            length = self.path_len.min(PATH_CAPACITY);
            text[..length].copy_from_slice(&self.path[..length]);
        } else {
            length = platform.home_dir(&mut text).min(PATH_CAPACITY);

            if length > 0 && text[length - 1] != b'/' && length < PATH_CAPACITY {
                text[length] = b'/';
                length += 1;
            }

            let name = b"paint.bmp";

            if length + name.len() <= PATH_CAPACITY {
                text[length..length + name.len()].copy_from_slice(name);
                length += name.len();
            }
        }

        self.dialog = Some(Dialog { kind, text, length });
    }

    /// Текущий цвет рисования: выбранный на градиенте или в палитре.
    fn current_color(&self) -> u32 {
        self.custom_color.unwrap_or(self.palette[self.color])
    }

    /// Выбирает цвет по точке на градиентном поле.
    fn pick_gradient(&mut self, field: Rect, x: i32, y: i32) {
        let x = x.clamp(field.x, field.x + field.width - 1);
        let y = y.clamp(field.y, field.y + field.height - 1);
        let radius = (field.width.min(field.height) as f32 - 2.0) / 2.0;
        let center_x = field.x as f32 + field.width as f32 / 2.0;
        let center_y = field.y as f32 + field.height as f32 / 2.0;
        let dx = (x as f32 - center_x) / radius;
        let dy = (center_y - y as f32) / radius;
        let distance = sqrt(dx * dx + dy * dy).clamp(0.0, 1.0);
        let hue = wrap_degrees(atan2(dy, dx) * 180.0 / core::f32::consts::PI);
        let saturation = round_f32(distance * 255.0) as u8;

        self.custom_color = Some(hsl_to_rgb(hue, saturation, GRADIENT_LIGHTNESS));
        self.marker = Some((hue, saturation));
    }

    /// Выделяет память под градиентное поле и строит его один раз.
    fn ensure_gradient(&mut self, platform: &mut dyn Platform) -> bool {
        if self.gradient.is_none() {
            if let Some(mut surface) =
                Surface::allocate(platform, GRADIENT_SIZE as u32, GRADIENT_SIZE as u32)
            {
                render_gradient(&mut surface);
                self.gradient = Some(surface);
            }
        }

        self.gradient.is_some()
    }

    /// Выполняет введённый путь.
    fn confirm_dialog(&mut self, platform: &mut dyn Platform) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };

        if dialog.length == 0 {
            self.status = Some((tr(Text::PaintPathEmpty), false));
            return;
        }

        let path = &dialog.text[..dialog.length];

        if dialog.kind == DialogKind::Open {
            match self.load_image(platform, path) {
                Ok(()) => {
                    self.set_path(path);
                    self.status = Some((tr(Text::PaintOpened), true));
                }
                Err(message) => self.status = Some((message, false)),
            }
            return;
        }

        // Сохранение: незнакомое расширение заменяем на .bmp.
        let mut save_path = dialog.text;
        let mut save_len = dialog.length;

        if !extension_is(&save_path[..save_len], b"png")
            && !extension_is(&save_path[..save_len], b"bmp")
        {
            let suffix = b".bmp";

            if save_len + suffix.len() > PATH_CAPACITY {
                self.status = Some((tr(Text::PaintSaveFailed), false));
                return;
            }

            save_path[save_len..save_len + suffix.len()].copy_from_slice(suffix);
            save_len += suffix.len();
        }

        match self.save_image(platform, &save_path[..save_len]) {
            Ok(()) => {
                self.set_path(&save_path[..save_len]);
                self.status = Some((tr(Text::PaintSaved), true));
            }
            Err(_) => self.status = Some((tr(Text::PaintSaveFailed), false)),
        }
    }

    fn set_path(&mut self, path: &[u8]) {
        self.path_len = path.len().min(PATH_CAPACITY);
        self.path[..self.path_len].copy_from_slice(&path[..self.path_len]);
    }

    /// Загружает BMP/PNG в холст, сохраняя пропорции.
    fn load_image(
        &mut self,
        platform: &mut dyn Platform,
        path: &[u8],
    ) -> Result<(), &'static [u8]> {
        let (source_width, source_height) = image::dimensions(platform, path)?;
        let (width, height) = fitted_size(source_width, source_height);
        self.ensure_canvas(platform);

        let Some(canvas) = self.canvas.as_mut() else {
            return Err(tr(Text::PaintNoMemory));
        };

        if !canvas.resize(width, height) {
            return Err(tr(Text::PaintNoMemory));
        }

        image::decode(platform, path, canvas, Scale::Fit)?;
        Ok(())
    }

    /// Сохраняет холст как BMP или PNG по расширению.
    fn save_image(
        &mut self,
        platform: &mut dyn Platform,
        path: &[u8],
    ) -> Result<(), &'static [u8]> {
        self.ensure_canvas(platform);

        if self.canvas.is_none() || !self.ensure_save_buffer(platform) {
            return Err(tr(Text::PaintNoMemory));
        }

        let canvas = self.canvas.as_ref().unwrap();
        let buffer = self.save_buffer.as_mut().unwrap();
        let length = if extension_is(path, b"png") {
            write_png(buffer, canvas)
        } else {
            write_bmp(buffer, canvas)
        };

        platform.save_binary_file(path, &buffer[..length])?;
        Ok(())
    }

    /// Сохраняет холст в текущий файл или открывает диалог.
    fn quick_save(&mut self, platform: &mut dyn Platform) {
        if self.path_len == 0 {
            self.begin_dialog(platform, DialogKind::Save);
            return;
        }

        let mut path = [0u8; PATH_CAPACITY];
        let length = self.path_len.min(PATH_CAPACITY);
        path[..length].copy_from_slice(&self.path[..length]);

        match self.save_image(platform, &path[..length]) {
            Ok(()) => self.status = Some((tr(Text::PaintSaved), true)),
            Err(_) => self.status = Some((tr(Text::PaintSaveFailed), false)),
        }
    }

    /// Обрабатывает клавиши и ввод в диалоге.
    pub fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> bool {
        if self.dialog.is_some() {
            match key {
                Key::Enter => self.confirm_dialog(platform),
                Key::Escape => self.dialog = None,
                _ => {
                    let dialog = self.dialog.as_mut().unwrap();

                    match key {
                        Key::Char(ch) if ch >= 0x20 => {
                            if dialog.length < PATH_CAPACITY {
                                dialog.text[dialog.length] = ch;
                                dialog.length += 1;
                            }
                        }
                        Key::Backspace => {
                            dialog.length = dialog.length.saturating_sub(1);
                        }
                        _ => {}
                    }
                }
            }

            return true;
        }

        self.status = None;

        match key {
            Key::Control(b'o') => self.begin_dialog(platform, DialogKind::Open),
            Key::Control(b's') => self.quick_save(platform),
            Key::Char(b'b') | Key::Char(b'B') => self.tool = Tool::Brush,
            Key::Char(b'e') | Key::Char(b'E') => self.tool = Tool::Eraser,
            Key::Char(b'l') | Key::Char(b'L') => self.tool = Tool::Line,
            Key::Char(b'r') | Key::Char(b'R') => self.tool = Tool::Rectangle,
            Key::Char(b'o') | Key::Char(b'O') => self.tool = Tool::Ellipse,
            Key::Char(b'f') | Key::Char(b'F') => self.tool = Tool::Fill,
            Key::Char(b'1') => self.brush = 1,
            Key::Char(b'2') => self.brush = 2,
            Key::Char(b'4') => self.brush = 4,
            Key::Char(b'8') => self.brush = 8,
            Key::Delete => {
                if let Some(canvas) = self.canvas.as_mut() {
                    if let Some(pixels) = canvas_pixels(canvas) {
                        pixels.fill(WHITE);
                    }
                }
                self.cancel_stroke();
            }
            Key::Escape => {
                self.cancel_stroke();
                return true;
            }
            _ => return false,
        }

        true
    }

    /// Рисует панель, холст, палитру и подсказку.
    pub fn paint(&mut self, platform: &mut dyn Platform, area: Rect) {
        self.ensure_canvas(platform);

        platform.fill_rect(area.x, area.y, area.width, area.height, PANEL_COLOR);

        self.paint_toolbar(platform, area);
        self.paint_canvas(platform, area);
        self.paint_palette(platform, area);
        self.paint_status(platform, area);
        self.paint_dialog(platform, area);
    }

    fn paint_toolbar(&self, platform: &mut dyn Platform, area: Rect) {
        let toolbar = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: TOOLBAR_HEIGHT,
        };

        platform.fill_rect(
            toolbar.x,
            toolbar.y,
            toolbar.width,
            toolbar.height,
            PANEL_COLOR,
        );
        platform.fill_rect(
            toolbar.x,
            toolbar.y + toolbar.height - 1,
            toolbar.width,
            1,
            PANEL_BORDER,
        );

        for (index, tool) in TOOLS.iter().enumerate() {
            let rect = tool_button(area, index);
            let selected = self.tool == *tool;
            paint_button(platform, rect, selected);
            paint_tool_icon(platform, rect, *tool);
        }

        let clear = clear_button(area);
        paint_button(platform, clear, false);
        paint_clear_icon(platform, clear);

        for (index, &size) in SIZES.iter().enumerate() {
            let rect = size_button(area, index);
            let selected = self.brush == size;
            paint_button(platform, rect, selected);

            let text = match size {
                1 => &b"1"[..],
                2 => &b"2"[..],
                4 => &b"4"[..],
                _ => &b"8"[..],
            };

            platform.draw_text(
                rect.x + (rect.width - 8) / 2,
                rect.y + (rect.height - 16) / 2,
                text,
                TEXT_COLOR,
                if selected { BUTTON_HOVER } else { BUTTON_COLOR },
            );
        }

        let open = open_button(area);
        paint_button(platform, open, false);
        paint_open_icon(platform, open);

        let save = save_button(area);
        paint_button(platform, save, false);
        paint_save_icon(platform, save);

    }

    fn paint_canvas(&self, platform: &mut dyn Platform, area: Rect) {
        let rect = self.canvas_rect(area);

        platform.fill_rect(rect.x, rect.y, rect.width, rect.height, 0x00ffffff);
        platform.draw_rect(
            rect.x - 1,
            rect.y - 1,
            rect.width + 2,
            rect.height + 2,
            PANEL_BORDER,
        );

        let Some(canvas) = self.canvas.as_ref() else {
            let message = tr(Text::PaintNoMemory);
            platform.draw_text(rect.x + 12, rect.y + 12, message, 0x00ff6060, 0x00ffffff);
            return;
        };

        // Построчно переводим RGB565 в цвет и отдаём платформе одним
        // write_rect: так перерисовка остаётся быстрой.
        let mut row = [0u32; MAX_CANVAS_W];
        let width = canvas.width as usize;
        let visible_rows = (rect.height.max(0) as usize).min(canvas.height as usize);
        let pixels = canvas.pixels();

        for y in 0..visible_rows {
            let start = y * width;

            for x in 0..width.min(MAX_CANVAS_W) {
                row[x] = rgb565_to_u32(pixels[start + x]);
            }

            platform.write_rect(
                rect.x,
                rect.y + y as i32,
                width as i32,
                1,
                &row[..width.min(MAX_CANVAS_W)],
            );
        }

        if let Some(shape) = self.shape {
            self.paint_preview(platform, rect, shape);
        }
    }

    fn paint_preview(&self, platform: &mut dyn Platform, rect: Rect, shape: Shape) {
        let color = self.palette[self.color];

        match self.tool {
            Tool::Line => draw_screen_line(
                platform,
                rect,
                shape.start.0,
                shape.start.1,
                shape.end.0,
                shape.end.1,
                color,
            ),
            Tool::Rectangle => {
                let left = shape.start.0.min(shape.end.0);
                let right = shape.start.0.max(shape.end.0);
                let top = shape.start.1.min(shape.end.1);
                let bottom = shape.start.1.max(shape.end.1);

                platform.draw_rect(
                    rect.x + left,
                    rect.y + top,
                    (right - left).max(1),
                    (bottom - top).max(1),
                    color,
                );
            }
            Tool::Ellipse => {
                let left = shape.start.0.min(shape.end.0);
                let right = shape.start.0.max(shape.end.0);
                let top = shape.start.1.min(shape.end.1);
                let bottom = shape.start.1.max(shape.end.1);
                let center_x = (left + right) as f32 / 2.0;
                let center_y = (top + bottom) as f32 / 2.0;
                let radius_x = ((right - left) as f32 / 2.0).max(1.0);
                let radius_y = ((bottom - top) as f32 / 2.0).max(1.0);
                let steps = ((radius_x.max(radius_y) * 8.0) as i32).clamp(64, 1024);
                let mut previous = (left, (top + bottom) / 2);

                for step in 1..=steps {
                    let angle = step as f32 / steps as f32 * core::f32::consts::TAU;
                    let point = (
                        round_f32(center_x + radius_x * cos(angle)),
                        round_f32(center_y + radius_y * sin(angle)),
                    );

                    draw_screen_line(
                        platform,
                        rect,
                        previous.0,
                        previous.1,
                        point.0,
                        point.1,
                        color,
                    );
                    previous = point;
                }
            }
            _ => {}
        }
    }

    fn paint_palette(&mut self, platform: &mut dyn Platform, area: Rect) {
        let y = self.palette_y(area);

        platform.fill_rect(area.x, y, area.width, PALETTE_HEIGHT, PANEL_COLOR);

        for index in 0..PALETTE_LEN {
            let rect = swatch_rect(self, area, index);
            platform.fill_rect(rect.x, rect.y, rect.width, rect.height, self.palette[index]);
        }

        // Пока цвет взят с градиента, рамку на образце не показываем:
        // рисуем не им.
        if self.custom_color.is_none() {
            let selected = swatch_rect(self, area, self.color);
            platform.draw_rect(
                selected.x - 1,
                selected.y - 1,
                selected.width + 2,
                selected.height + 2,
                0x00ffffff,
            );
            platform.draw_rect(
                selected.x,
                selected.y,
                selected.width,
                selected.height,
                SELECTED_COLOR,
            );
        }

        let gradient = gradient_rect(self, area);

        if self.ensure_gradient(platform) {
            let mut row = [0u32; GRADIENT_SIZE];

            if let Some(surface) = self.gradient.as_ref() {
                let pixels = surface.pixels();

                for row_index in 0..GRADIENT_SIZE {
                    let start = row_index * GRADIENT_SIZE;

                    for column in 0..GRADIENT_SIZE {
                        row[column] = rgb565_to_u32(pixels[start + column]);
                    }

                    platform.write_rect(
                        gradient.x,
                        gradient.y + row_index as i32,
                        GRADIENT_SIZE as i32,
                        1,
                        &row,
                    );
                }
            }
        } else {
            platform.draw_text(
                gradient.x,
                gradient.y + 12,
                tr(Text::PaintNoMemory),
                0x00ff6060,
                PANEL_COLOR,
            );
        }

        platform.draw_rect(
            gradient.x - 1,
            gradient.y - 1,
            gradient.width + 2,
            gradient.height + 2,
            PANEL_BORDER,
        );

        if let Some((hue, saturation)) = self.marker {
            let radius = saturation as f32 / 255.0 * (GRADIENT_SIZE as f32 / 2.0 - 1.0);
            let angle = hue * core::f32::consts::PI / 180.0;
            let marker_x = gradient.x
                + (GRADIENT_SIZE as f32 / 2.0 + radius * cos(angle)) as i32;
            let marker_y = gradient.y
                + (GRADIENT_SIZE as f32 / 2.0 - radius * sin(angle)) as i32;

            platform.draw_rect(marker_x - 3, marker_y - 3, 7, 7, 0x00000000);
            platform.draw_rect(marker_x - 2, marker_y - 2, 5, 5, 0x00ffffff);
        }
    }

    fn paint_status(&self, platform: &mut dyn Platform, area: Rect) {
        let y = self.status_y(area);

        platform.fill_rect(area.x, y, area.width, STATUS_HEIGHT, PANEL_COLOR);

        if let Some((message, success)) = self.status {
            platform.draw_text(
                area.x + 6,
                y + 1,
                message,
                if success { 0x0060e080 } else { 0x00ff6060 },
                PANEL_COLOR,
            );
            return;
        }

        platform.draw_text(
            area.x + 6,
            y + 1,
            self.tool.name(),
            TEXT_COLOR,
            PANEL_COLOR,
        );
        let hint = tr(Text::PaintHint);
        platform.draw_text(
            area.x + area.width - hint.len() as i32 * 8 - 6,
            y + 1,
            hint,
            TEXT_COLOR,
            PANEL_COLOR,
        );
    }

    fn paint_dialog(&self, platform: &mut dyn Platform, area: Rect) {
        let Some(dialog) = self.dialog.as_ref() else {
            return;
        };

        let width = (area.width - 40).min(460).max(240);
        let height = 92;
        let x = area.x + (area.width - width) / 2;
        let y = area.y + (area.height - height) / 2;

        platform.fill_rect(x, y, width, height, PANEL_COLOR);
        platform.draw_rect(x, y, width, height, SELECTED_COLOR);

        let title = if dialog.kind == DialogKind::Open {
            tr(Text::PaintOpen)
        } else {
            tr(Text::PaintSaveAs)
        };

        platform.draw_text(x + 10, y + 10, title, TEXT_COLOR, PANEL_COLOR);
        platform.fill_rect(x + 10, y + 32, width - 20, 24, 0x000c1014);
        platform.draw_rect(x + 10, y + 32, width - 20, 24, PANEL_BORDER);

        // Длинный путь показываем хвостом, чтобы было видно имя файла.
        let capacity = ((width - 26) / 8).max(1) as usize;
        let start = dialog.length.saturating_sub(capacity);
        platform.draw_text(
            x + 14,
            y + 36,
            &dialog.text[start..dialog.length],
            TEXT_COLOR,
            0x000c1014,
        );

        platform.draw_text(
            x + 10,
            y + height - 20,
            tr(Text::PaintDialogHint),
            0x008098a8,
            PANEL_COLOR,
        );
    }

}

const TOOLS: [Tool; 6] = [
    Tool::Brush,
    Tool::Eraser,
    Tool::Line,
    Tool::Rectangle,
    Tool::Ellipse,
    Tool::Fill,
];

const SIZES: [i32; 4] = [1, 2, 4, 8];

/// Геометрия кнопки инструмента.
fn tool_button(area: Rect, index: usize) -> Rect {
    Rect {
        x: area.x + 6 + index as i32 * 34,
        y: area.y + 5,
        width: 30,
        height: 26,
    }
}

/// Геометрия кнопки очистки.
fn clear_button(area: Rect) -> Rect {
    Rect {
        x: area.x + 6 + TOOLS.len() as i32 * 34 + 14,
        y: area.y + 5,
        width: 30,
        height: 26,
    }
}

/// Геометрия кнопки размера кисти.
fn size_button(area: Rect, index: usize) -> Rect {
    Rect {
        x: clear_button(area).x + 34 + 14 + index as i32 * 30,
        y: area.y + 5,
        width: 26,
        height: 26,
    }
}

fn open_button(area: Rect) -> Rect {
    Rect {
        x: area.x + 404,
        y: area.y + 5,
        width: 30,
        height: 26,
    }
}

fn save_button(area: Rect) -> Rect {
    Rect {
        x: area.x + 442,
        y: area.y + 5,
        width: 30,
        height: 26,
    }
}

/// Геометрия цветового образца в строке из 16 цветов.
fn swatch_rect(paint: &Paint, area: Rect, index: usize) -> Rect {
    Rect {
        x: area.x + 6 + index as i32 * SWATCH_STEP,
        y: paint.palette_y(area) + 5,
        width: SWATCH_SIZE,
        height: SWATCH_SIZE,
    }
}

/// Градиентное поле выбора цвета под образцами, у левого края окна.
fn gradient_rect(paint: &Paint, area: Rect) -> Rect {
    Rect {
        x: area.x + 6,
        y: paint.palette_y(area) + 5 + SWATCH_SIZE + 8,
        width: GRADIENT_SIZE as i32,
        height: GRADIENT_SIZE as i32,
    }
}

/// Размер холста при открытии картинки: вписываем в 600x400 без искажений,
/// но маленькие изображения не растягиваем.
fn fitted_size(width: u32, height: u32) -> (u32, u32) {
    let width64 = width as u64;
    let height64 = height as u64;
    let max_width = MAX_CANVAS_W as u64;
    let max_height = MAX_CANVAS_H as u64;

    if width64 <= max_width && height64 <= max_height {
        return (width.max(1), height.max(1));
    }

    if width64 * max_height > height64 * max_width {
        (
            MAX_CANVAS_W as u32,
            ((height64 * max_width / width64).max(1)) as u32,
        )
    } else {
        (
            ((width64 * max_height / height64).max(1)) as u32,
            MAX_CANVAS_H as u32,
        )
    }
}

/// Расширение файла (сразу после последней точки).
fn extension(path: &[u8]) -> &[u8] {
    let mut start = path.len();

    while start > 0 {
        start -= 1;

        if path[start] == b'/' {
            return b"";
        }

        if path[start] == b'.' {
            return &path[start + 1..];
        }
    }

    b""
}

/// Совпадает ли расширение с `wanted` без учёта регистра.
fn extension_is(path: &[u8], wanted: &[u8]) -> bool {
    let actual = extension(path);

    actual.len() == wanted.len()
        && actual
            .iter()
            .zip(wanted)
            .all(|(&left, &right)| left.eq_ignore_ascii_case(&right))
}

fn canvas_pixels(surface: &mut Surface) -> Option<&mut [u16]> {
    Some(surface.pixels_mut())
}

fn rgb565(color: u32) -> u16 {
    let red = (color >> 16) as u8;
    let green = (color >> 8) as u8;
    let blue = color as u8;

    (((red as u16) & 0xf8) << 8)
        | (((green as u16) & 0xfc) << 3)
        | ((blue as u16) >> 3)
}

fn rgb565_components(color: u16) -> (u8, u8, u8) {
    // Расширяем 5/6/5 бит до 8 бит с повтором старших разрядов.
    let red = ((color >> 11) & 0x1f) as u8;
    let green = ((color >> 5) & 0x3f) as u8;
    let blue = (color & 0x1f) as u8;

    (
        (red << 3) | (red >> 2),
        (green << 2) | (green >> 4),
        (blue << 3) | (blue >> 2),
    )
}

fn rgb565_to_u32(color: u16) -> u32 {
    let (red, green, blue) = rgb565_components(color);
    ((red as u32) << 16) | ((green as u32) << 8) | blue as u32
}

fn paint_button(platform: &mut dyn Platform, rect: Rect, selected: bool) {
    let fill = if selected { BUTTON_HOVER } else { BUTTON_COLOR };

    platform.fill_rect(rect.x, rect.y, rect.width, rect.height, fill);
    platform.draw_rect(
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        if selected { SELECTED_COLOR } else { PANEL_BORDER },
    );
}

/// Рисует пиктограмму инструмента в кнопке.
fn paint_tool_icon(platform: &mut dyn Platform, rect: Rect, tool: Tool) {
    let cx = rect.x + rect.width / 2;
    let cy = rect.y + rect.height / 2;

    match tool {
        Tool::Brush => {
            for offset in 0..10 {
                platform.fill_rect(cx - 7 + offset, cy + 6 - offset, 3, 3, TEXT_COLOR);
            }
            platform.fill_rect(cx + 2, cy - 8, 5, 5, 0x00f0d020);
        }
        Tool::Eraser => {
            platform.fill_rect(cx - 8, cy - 5, 16, 10, 0x00f0c8a0);
            platform.fill_rect(cx - 2, cy - 5, 10, 10, 0x00d0a070);
        }
        Tool::Line => {
            for offset in 0..14 {
                platform.fill_rect(cx - 7 + offset, cy + 7 - offset, 2, 2, TEXT_COLOR);
            }
        }
        Tool::Rectangle => {
            platform.draw_rect(cx - 8, cy - 6, 16, 12, TEXT_COLOR);
        }
        Tool::Ellipse => {
            let mut previous = (cx - 8, cy);

            for step in 1..=24 {
                let angle = step as f32 / 24.0 * core::f32::consts::TAU;
                let point = (
                    cx + round_f32(8.0 * cos(angle)),
                    cy + round_f32(6.0 * sin(angle)),
                );

                for offset in 0..=4 {
                    let x = previous.0 + (point.0 - previous.0) * offset / 4;
                    let y = previous.1 + (point.1 - previous.1) * offset / 4;
                    platform.fill_rect(x, y, 1, 1, TEXT_COLOR);
                }

                previous = point;
            }
        }
        Tool::Fill => {
            platform.fill_rect(cx - 8, cy - 7, 10, 8, 0x00c0c0c0);
            platform.fill_rect(cx - 6, cy - 1, 10, 7, 0x00c0c0c0);
            platform.fill_rect(cx + 3, cy + 4, 3, 5, 0x0038a0e0);
            platform.fill_rect(cx + 4, cy + 8, 1, 2, 0x0038a0e0);
        }
    }
}

fn paint_clear_icon(platform: &mut dyn Platform, rect: Rect) {
    let cx = rect.x + rect.width / 2;
    let cy = rect.y + rect.height / 2;

    for offset in [-1i32, 1] {
        for step in 0..9 {
            platform.fill_rect(cx - 7 + step, cy + offset * (7 - step), 2, 2, 0x00ff7070);
        }
    }
}

fn paint_open_icon(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 8, y + 9, 14, 4, 0x00e0b040);
    platform.fill_rect(x + 7, y + 12, 17, 10, 0x00e0b040);
    platform.draw_rect(x + 7, y + 12, 17, 10, 0x00a07820);
}

fn paint_save_icon(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 9, y + 7, 14, 14, 0x003060c0);
    platform.draw_rect(x + 9, y + 7, 14, 14, 0x00a8bccc);
    platform.fill_rect(x + 12, y + 8, 8, 5, 0x00e0e0e0);
    platform.fill_rect(x + 12, y + 16, 8, 4, 0x00c0c0c0);
}

/// Отрезок в координатах холста, но пикселями экрана.
fn draw_screen_line(
    platform: &mut dyn Platform,
    rect: Rect,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: u32,
) {
    let mut x = rect.x + x0;
    let mut y = rect.y + y0;
    let target_x = rect.x + x1;
    let target_y = rect.y + y1;
    let dx = (target_x - x).abs();
    let dy = -(target_y - y).abs();
    let step_x = if x < target_x { 1 } else { -1 };
    let step_y = if y < target_y { 1 } else { -1 };
    let mut error = dx + dy;

    loop {
        platform.fill_rect(x, y, 1, 1, color);

        if x == target_x && y == target_y {
            break;
        }

        let twice = 2 * error;

        if twice >= dy {
            error += dy;
            x += step_x;
        }

        if twice <= dx {
            error += dx;
            y += step_y;
        }
    }
}

/// Сохраняет холст как 24-битный BMP.
fn write_bmp(out: &mut [u8], canvas: &Surface) -> usize {
    let width = canvas.width as usize;
    let height = canvas.height as usize;
    let stride = (width * 3 + 3) & !3;
    let size = 54 + stride * height;

    out[..size].fill(0);
    out[0] = b'B';
    out[1] = b'M';
    put_u32(out, 2, size as u32);
    put_u32(out, 10, 54);
    put_u32(out, 14, 40);
    put_u32(out, 18, width as u32);
    put_u32(out, 22, height as u32);
    put_u16(out, 26, 1);
    put_u16(out, 28, 24);
    put_u32(out, 34, (stride * height) as u32);
    put_u32(out, 38, 2835);
    put_u32(out, 42, 2835);

    let pixels = canvas.pixels();

    for row in 0..height {
        let source = (height - 1 - row) * width;
        let target = 54 + row * stride;

        for x in 0..width {
            let (red, green, blue) = rgb565_components(pixels[source + x]);
            let offset = target + x * 3;
            out[offset] = blue;
            out[offset + 1] = green;
            out[offset + 2] = red;
        }
    }

    size
}

/// Сохраняет холст как truecolor PNG без сжатия (stored DEFLATE).
fn write_png(out: &mut [u8], canvas: &Surface) -> usize {
    let width = canvas.width as usize;
    let height = canvas.height as usize;
    let row_bytes = 1 + width * 3;

    out[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");

    // IHDR.
    put_u32be(out, 8, 13);
    out[12..16].copy_from_slice(b"IHDR");
    put_u32be(out, 16, width as u32);
    put_u32be(out, 20, height as u32);
    out[24] = 8; // 8 бит на канал
    out[25] = 2; // truecolor RGB
    out[26] = 0;
    out[27] = 0;
    out[28] = 0;
    let ihdr_crc = crc32(&out[12..29]);
    put_u32be(out, 29, ihdr_crc);

    // IDAT: zlib-поток из stored-блоков.
    let idat_start = 33;
    let zlib_start = 41;
    out[zlib_start] = 0x78;
    out[zlib_start + 1] = 0x01;

    let mut position = zlib_start + 2;
    let mut adler_a = 1u32;
    let mut adler_b = 0u32;
    let pixels = canvas.pixels();

    // Каждая строка — отдельный stored-блок DEFLATE. Строка заведомо
    // короче 65535 байт, поэтому блоки собираются без промежуточного
    // буфера на весь кадр.
    for row in 0..height {
        let last = row + 1 == height;
        out[position] = if last { 1 } else { 0 };
        put_u16(out, position + 1, row_bytes as u16);
        put_u16(out, position + 3, !(row_bytes as u16));
        position += 5;

        // Фильтр строки PNG: None. Байт 0 не меняет `adler_a`, но
        // участвует в `adler_b`, поэтому контрольная сумма учитывает его.
        out[position] = 0;
        adler_b = (adler_b + adler_a) % 65521;
        position += 1;

        for x in 0..width {
            let (red, green, blue) = rgb565_components(pixels[row * width + x]);

            for byte in [red, green, blue] {
                out[position] = byte;
                position += 1;
                adler_a = (adler_a + byte as u32) % 65521;
                adler_b = (adler_b + adler_a) % 65521;
            }
        }
    }

    let adler = (adler_b << 16) | adler_a;
    put_u32be(out, position, adler);
    position += 4;

    let zlib_length = position - zlib_start;
    put_u32be(out, idat_start, zlib_length as u32);
    out[idat_start + 4..idat_start + 8].copy_from_slice(b"IDAT");
    let idat_crc = crc32(&out[idat_start + 4..position]);
    put_u32be(out, position, idat_crc);
    position += 4;

    // IEND.
    put_u32be(out, position, 0);
    out[position + 4..position + 8].copy_from_slice(b"IEND");
    put_u32be(out, position + 8, 0xae42_6082);
    position + 12
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;

    for &byte in data {
        crc ^= byte as u32;

        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }

    !crc
}

fn put_u16(out: &mut [u8], offset: usize, value: u16) {
    out[offset] = value as u8;
    out[offset + 1] = (value >> 8) as u8;
}

/// Запись 32-битного числа в big-endian (формат PNG).
fn put_u32be(out: &mut [u8], offset: usize, value: u32) {
    out[offset] = (value >> 24) as u8;
    out[offset + 1] = (value >> 16) as u8;
    out[offset + 2] = (value >> 8) as u8;
    out[offset + 3] = value as u8;
}

fn put_u32(out: &mut [u8], offset: usize, value: u32) {
    out[offset] = value as u8;
    out[offset + 1] = (value >> 8) as u8;
    out[offset + 2] = (value >> 16) as u8;
    out[offset + 3] = (value >> 24) as u8;
}

// В no_std нет f32::sin/cos из libm. Ряды Тейлора достаточны для
// пиктограмм и контуров эллипса.
fn sin(mut x: f32) -> f32 {
    const PI: f32 = core::f32::consts::PI;
    x = ((x + PI) % (2.0 * PI)) - PI;

    let mut term = x;
    let mut sum = x;

    for n in 1..8 {
        let denominator = ((2 * n) * (2 * n + 1)) as f32;
        term *= -x * x / denominator;
        sum += term;
    }

    sum
}

fn cos(x: f32) -> f32 {
    sin(x + core::f32::consts::FRAC_PI_2)
}

/// Округление f32 до ближайшего целого (в core метода `round` нет).
fn round_f32(value: f32) -> i32 {
    if value >= 0.0 {
        (value + 0.5) as i32
    } else {
        (value - 0.5) as i32
    }
}

/// Приводит угол к диапазону 0..360.
fn wrap_degrees(value: f32) -> f32 {
    let mut result = value % 360.0;

    if result < 0.0 {
        result += 360.0;
    }

    result
}

/// Квадратный корень для неотрицательного f32 (в core нет `sqrt`).
fn sqrt(value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }

    let mut result = value;

    for _ in 0..10 {
        result = 0.5 * (result + value / result);
    }

    result
}

fn abs_f32(value: f32) -> f32 {
    if value < 0.0 { -value } else { value }
}

/// Арктангенс через ряд с приведением аргумента к |t| <= 0.42.
fn atan_small(value: f32) -> f32 {
    let square = value * value;
    let mut term = value;
    let mut sum = value;
    let mut n = 1;

    while n < 10 {
        term *= -square;
        sum += term / (2 * n + 1) as f32;
        n += 1;
    }

    sum
}

fn atan(value: f32) -> f32 {
    let negative = value < 0.0;
    let magnitude = abs_f32(value);
    let result = if magnitude > 1.0 {
        core::f32::consts::FRAC_PI_2 - atan_small(1.0 / magnitude)
    } else if magnitude > 0.414_213_56 {
        core::f32::consts::FRAC_PI_4 + atan_small((magnitude - 1.0) / (magnitude + 1.0))
    } else {
        atan_small(magnitude)
    };

    if negative { -result } else { result }
}

/// Арктангенс двух аргументов (нужен для поля выбора цвета).
fn atan2(y: f32, x: f32) -> f32 {
    use core::f32::consts::{FRAC_PI_2, PI};

    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        let base = atan(y / x);

        if y >= 0.0 { base + PI } else { base - PI }
    } else if y > 0.0 {
        FRAC_PI_2
    } else if y < 0.0 {
        -FRAC_PI_2
    } else {
        0.0
    }
}

/// HSL (тон в градусах, насыщенность и яркость 0..255) в 0x00RRGGBB.
fn hsl_to_rgb(hue: f32, saturation: u8, lightness: u8) -> u32 {
    let h = wrap_degrees(hue) / 360.0;
    let s = saturation as f32 / 255.0;
    let l = lightness as f32 / 255.0;
    let chroma = (1.0 - abs_f32(2.0 * l - 1.0)) * s;
    let sector = h * 6.0;
    let second = chroma * (1.0 - abs_f32(sector % 2.0 - 1.0));
    let (red, green, blue) = match sector as i32 {
        0 | 6 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    let base = l - chroma / 2.0;
    let to_byte = |value: f32| -> u32 {
        ((value + base) * 255.0 + 0.5).clamp(0.0, 255.0) as u32
    };

    (to_byte(red) << 16) | (to_byte(green) << 8) | to_byte(blue)
}

/// Строит радиальное поле «тон — насыщенность» постоянной яркости.
fn render_gradient(surface: &mut Surface) {
    let size = GRADIENT_SIZE;
    let radius = size as f32 / 2.0;
    let pixels = surface.pixels_mut();

    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - radius) / radius;
            let dy = (radius - (y as f32 + 0.5)) / radius;
            let distance = sqrt(dx * dx + dy * dy).clamp(0.0, 1.0);
            let hue = atan2(dy, dx) * 180.0 / core::f32::consts::PI;
            let color = hsl_to_rgb(
                hue,
                round_f32(distance * 255.0) as u8,
                GRADIENT_LIGHTNESS,
            );

            if let Some(pixel) = pixels.get_mut(y * size + x) {
                *pixel = rgb565(color);
            }
        }
    }
}
