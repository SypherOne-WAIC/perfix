// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Декодирование PNG, BMP и GIF для pview, браузера и фона рабочего стола.
//!
//! Декодер читает файл кусками через [`Platform::read_file_range`] и
//! сразу уменьшает изображение до целевого размера. Поэтому даже
//! большая фотография не требует буфера на весь файл.
//!
//! Поддерживаются PNG (8/16 бит, RGB, RGBA, grayscale, palette,
//! прозрачность alpha/tRNS, interlace Adam7), BMP (1/4/8-битная
//! палитра, 16-битный RGB555 и BI_BITFIELDS/RGB565, 24/32 бита;
//! без RLE-сжатия) и GIF (первый кадр, глобальная и локальная палитры,
//! LZW, прозрачность, interlaced).

use crate::locale::{tr, Text};
use crate::Platform;

/// Максимальная длина строки изображения.
const MAX_ROW_BYTES: usize = 32768;
/// Размер окна LZ77 в DEFLATE.
const WINDOW_SIZE: usize = 32768;
/// Сколько байт файла читать за один запрос к платформе.
const FILE_CHUNK: usize = 16384;
/// Сколько пикселей за раз отдавать во framebuffer при блите.
const BLIT_CHUNK: usize = 256;

/// Форматы пиксельных буферов сторонних приложений (`pdesk_draw_pixels`).
pub const PIXELS_RGB565: u32 = 1;
pub const PIXELS_RGB888: u32 = 2;
pub const PIXELS_XRGB8888: u32 = 3;

static mut ROW_A: [u8; MAX_ROW_BYTES] = [0; MAX_ROW_BYTES];
static mut ROW_B: [u8; MAX_ROW_BYTES] = [0; MAX_ROW_BYTES];
static mut INFLATE_WINDOW: [u8; WINDOW_SIZE] = [0; WINDOW_SIZE];

fn row_buffers() -> (&'static mut [u8], &'static mut [u8]) {
    unsafe {
        (
            &mut *core::ptr::addr_of_mut!(ROW_A),
            &mut *core::ptr::addr_of_mut!(ROW_B),
        )
    }
}

fn inflate_window() -> &'static mut [u8] {
    unsafe { &mut *core::ptr::addr_of_mut!(INFLATE_WINDOW) }
}

/// Расположение изображения в памяти.
pub struct Surface {
    data: &'static mut [u16],
    capacity: usize,
    pub width: u32,
    pub height: u32,
}

impl Surface {
    /// Выделяет поверхность под изображение.
    pub fn allocate(platform: &mut dyn Platform, width: u32, height: u32) -> Option<Self> {
        let pixels = (width as usize).checked_mul(height as usize)?;

        if pixels == 0 {
            return None;
        }

        let bytes = platform.allocate_buffer(pixels.checked_mul(2)?)?;
        let pointer = bytes.as_mut_ptr() as *mut u16;
        let data = unsafe {
            core::slice::from_raw_parts_mut(pointer, bytes.len() / 2)
        };

        Some(Self {
            capacity: data.len(),
            data,
            width,
            height,
        })
    }

    /// Пытается переиспользовать буфер под другой размер.
    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        let Some(pixels) = (width as usize).checked_mul(height as usize) else {
            return false;
        };

        if pixels == 0 || pixels > self.capacity {
            return false;
        }

        self.width = width;
        self.height = height;
        true
    }

    /// Пиксели в формате RGB565.
    pub fn pixels(&self) -> &[u16] {
        let length = (self.width as usize * self.height as usize).min(self.data.len());
        &self.data[..length]
    }

    /// Изменяемый доступ к пикселям RGB565 (для Paint).
    pub fn pixels_mut(&mut self) -> &mut [u16] {
        let length = (self.width as usize * self.height as usize).min(self.data.len());
        &mut self.data[..length]
    }

    /// Записывает пиксель, если координаты попадают в поверхность.
    fn set_pixel(&mut self, x: u32, y: u32, color: u16) {
        if x >= self.width || y >= self.height {
            return;
        }

        let index = y as usize * self.width as usize + x as usize;

        if let Some(pixel) = self.data.get_mut(index) {
            *pixel = color;
        }
    }
}

/// Как вписывать изображение в целевой прямоугольник.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// Вписать целиком, с полями.
    Fit,
    /// Заполнить целиком, обрезав лишнее.
    Cover,
}

/// Определяет формат и размер изображения.
pub fn dimensions(
    platform: &mut dyn Platform,
    name: &[u8],
) -> Result<(u32, u32), &'static [u8]> {
    let mut file = FileInput::new(platform, name)?;
    let mut signature = [0u8; 8];
    file.read_exact(&mut signature)?;
    drop(file);

    if signature == *b"\x89PNG\r\n\x1a\n" {
        let mut input = FileInput::new(platform, name)?;
        let (header, _, _) = read_png_header(&mut input)?;
        validate_size(header.width, header.height, header.row_bytes()?)?;
        return Ok((header.width, header.height));
    }

    if signature[..2] == *b"BM" {
        let header = read_bmp_header(platform, name)?;
        validate_size(header.width, header.height, header.row_bytes)?;
        return Ok((header.width, header.height));
    }

    if &signature[..4] == b"GIF8" {
        let mut input = FileInput::new(platform, name)?;
        let (width, height, _) = read_gif_header(&mut input)?;
        validate_size(width, height, width as usize * 3)?;
        return Ok((width, height));
    }

    Err(tr(Text::ImgFormat))
}

/// Декодирует изображение в `surface`.
pub fn decode(
    platform: &mut dyn Platform,
    name: &[u8],
    surface: &mut Surface,
    scale: Scale,
) -> Result<(), &'static [u8]> {
    let mut file = FileInput::new(platform, name)?;
    let mut signature = [0u8; 8];
    file.read_exact(&mut signature)?;
    drop(file);

    if signature == *b"\x89PNG\r\n\x1a\n" {
        let mut input = FileInput::new(platform, name)?;
        decode_png(&mut input, surface, scale)
    } else if signature[..2] == *b"BM" {
        let mut input = FileInput::new(platform, name)?;
        decode_bmp(&mut input, surface, scale)
    } else if &signature[..4] == b"GIF8" {
        let mut input = FileInput::new(platform, name)?;
        decode_gif(&mut input, surface, scale)
    } else {
        Err(tr(Text::ImgFormat))
    }
}

/// Декодирует изображение из буфера в памяти.
///
/// Формат определяется по сигнатуре: PNG или BMP. Повреждённые данные
/// возвращают ошибку, а не панику: все чтения проверяют границы.
pub fn decode_memory(
    platform: &mut dyn Platform,
    data: &[u8],
    surface: &mut Surface,
    scale: Scale,
) -> Result<(), &'static [u8]> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut input = MemoryInput::with_platform(data, platform);
        decode_png(&mut input, surface, scale)
    } else if data.starts_with(b"BM") {
        let mut input = MemoryInput::new(data);
        decode_bmp(&mut input, surface, scale)
    } else if data.starts_with(b"GIF8") {
        let mut input = MemoryInput::with_platform(data, platform);
        decode_gif(&mut input, surface, scale)
    } else {
        Err(tr(Text::ImgFormat))
    }
}

/// Определяет размеры изображения в памяти без полного декодирования.
pub fn dimensions_memory(data: &[u8]) -> Result<(u32, u32), &'static [u8]> {
    let mut input = MemoryInput::new(data);
    let mut signature = [0u8; 8];
    input.read_exact(&mut signature)?;

    if signature == *b"\x89PNG\r\n\x1a\n" {
        let mut input = MemoryInput::new(data);
        let (header, _, _) = read_png_header(&mut input)?;
        validate_size(header.width, header.height, header.row_bytes()?)?;
        return Ok((header.width, header.height));
    }

    if signature[..2] == *b"BM" {
        let mut input = MemoryInput::new(data);
        let header = read_bmp_header_from(&mut input)?;
        validate_size(header.width, header.height, header.row_bytes)?;
        return Ok((header.width, header.height));
    }

    if &signature[..4] == b"GIF8" {
        let mut input = MemoryInput::new(data);
        let (width, height, _) = read_gif_header(&mut input)?;
        validate_size(width, height, width as usize * 3)?;
        return Ok((width, height));
    }

    Err(tr(Text::ImgFormat))
}

fn validate_size(width: u32, height: u32, row_bytes: usize) -> Result<(), &'static [u8]> {
    if width == 0 || height == 0 || row_bytes > MAX_ROW_BYTES {
        Err(tr(Text::ImgTooLarge))
    } else {
        Ok(())
    }
}

/// Прямоугольник источника, который попадёт в кадр.
fn crop_rect(
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
    scale: Scale,
) -> (u32, u32, u32, u32) {
    if scale == Scale::Fit
        || source_width as u64 * target_height as u64
            == target_width as u64 * source_height as u64
    {
        return (0, 0, source_width, source_height);
    }

    if source_width as u64 * target_height as u64
        > target_width as u64 * source_height as u64
    {
        let width = (source_height as u64 * target_width as u64 / target_height as u64)
            .max(1) as u32;
        let x = (source_width - width) / 2;
        (x, 0, width, source_height)
    } else {
        let height = (source_width as u64 * target_height as u64 / target_width as u64)
            .max(1) as u32;
        let y = (source_height - height) / 2;
        (0, y, source_width, height)
    }
}

fn rgb565(red: u8, green: u8, blue: u8) -> u16 {
    (((red as u16) & 0xf8) << 8)
        | (((green as u16) & 0xfc) << 3)
        | ((blue as u16) >> 3)
}

fn rgb565_to_u32(color: u16) -> u32 {
    let red = ((color >> 11) & 0x1f) as u32;
    let green = ((color >> 5) & 0x3f) as u32;
    let blue = (color & 0x1f) as u32;

    ((red * 255 / 31) << 16) | ((green * 255 / 63) << 8) | (blue * 255 / 31)
}

/// Копирует прямоугольную часть поверхности 1:1 без масштабирования.
///
/// Используется для фона рабочего стола: он заранее приведён к размеру
/// экрана, поэтому при частичной перерисовке достаточно скопировать
/// нужный кусок.
pub fn blit_region(
    platform: &mut dyn Platform,
    surface: &Surface,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) {
    if width <= 0 || height <= 0 || x >= surface.width as i32 || y >= surface.height as i32 {
        return;
    }

    let start_x = x.max(0) as usize;
    let start_y = y.max(0) as usize;
    let end_x = ((x + width) as usize).min(surface.width as usize);
    let end_y = ((y + height) as usize).min(surface.height as usize);

    if end_x <= start_x || end_y <= start_y {
        return;
    }

    let stride = surface.width as usize;
    let count = end_x - start_x;
    let pixels = surface.pixels();
    let mut buffer = [0u32; BLIT_CHUNK];

    for row in start_y..end_y {
        let source = row * stride + start_x;
        let mut column = 0;

        while column < count {
            let take = (count - column).min(BLIT_CHUNK);

            for index in 0..take {
                buffer[index] = rgb565_to_u32(pixels[source + column + index]);
            }

            platform.write_rect(
                start_x as i32 + column as i32,
                row as i32,
                take as i32,
                1,
                &buffer[..take],
            );

            column += take;
        }
    }
}

/// Копирует пиксельный буфер приложения в клиентскую область окна.
///
/// Поддерживаются RGB565, упакованный RGB888 и XRGB8888. Буфер
/// принадлежит приложению и живёт в том же адресном пространстве.
#[allow(clippy::too_many_arguments)]
pub fn blit_pixels(
    platform: &mut dyn Platform,
    pointer: u32,
    stride: usize,
    format: u32,
    skip_x: usize,
    skip_y: usize,
    x: i32,
    y: i32,
    width: usize,
    height: usize,
) {
    if pointer == 0 || width == 0 || height == 0 {
        return;
    }

    let bytes_per_pixel = match format {
        PIXELS_RGB565 => 2usize,
        PIXELS_RGB888 => 3usize,
        PIXELS_XRGB8888 => 4usize,
        _ => return,
    };

    if stride < width.saturating_mul(bytes_per_pixel).saturating_add(skip_x * bytes_per_pixel) {
        return;
    }

    let base = pointer as *const u8;
    let mut buffer = [0u32; BLIT_CHUNK];

    for row in 0..height {
        let Some(row_offset) = (skip_y + row).checked_mul(stride) else {
            return;
        };
        let Some(offset) = row_offset.checked_add(skip_x.saturating_mul(bytes_per_pixel)) else {
            return;
        };
        let source = unsafe { base.add(offset) };
        let mut column = 0usize;

        while column < width {
            let take = (width - column).min(BLIT_CHUNK);

            for index in 0..take {
                let pixel = unsafe { source.add((column + index) * bytes_per_pixel) };

                buffer[index] = unsafe {
                    match format {
                        PIXELS_RGB565 => {
                            rgb565_to_u32(core::ptr::read_unaligned(pixel as *const u16))
                        }
                        PIXELS_RGB888 => {
                            let red = pixel.read();
                            let green = pixel.add(1).read();
                            let blue = pixel.add(2).read();
                            ((red as u32) << 16) | ((green as u32) << 8) | blue as u32
                        }
                        _ => core::ptr::read_unaligned(pixel as *const u32) & 0x00FF_FFFF,
                    }
                };
            }

            platform.write_rect(
                x + column as i32,
                y + row as i32,
                take as i32,
                1,
                &buffer[..take],
            );

            column += take;
        }
    }
}

/// Рисует поверхность, вписанную в прямоугольник (с сохранением пропорций).
pub fn blit_fit(
    platform: &mut dyn Platform,
    surface: &Surface,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) {
    if width <= 0 || height <= 0 || surface.width == 0 || surface.height == 0 {
        return;
    }

    let source_width = surface.width as i64;
    let source_height = surface.height as i64;
    let mut draw_width = width as i64;
    let mut draw_height = draw_width * source_height / source_width;

    if draw_height > height as i64 {
        draw_height = height as i64;
        draw_width = draw_height * source_width / source_height;
    }

    if draw_width < 1 {
        draw_width = 1;
    }

    if draw_height < 1 {
        draw_height = 1;
    }

    let draw_x = x + (width as i64 - draw_width) as i32 / 2;
    let draw_y = y + (height as i64 - draw_height) as i32 / 2;
    let pixels = surface.pixels();
    let mut buffer = [0u32; BLIT_CHUNK];

    for row in 0..draw_height {
        let source_y = (row * source_height / draw_height) as usize * source_width as usize;
        let mut column = 0i64;

        while column < draw_width {
            let count = (draw_width - column).min(BLIT_CHUNK as i64) as usize;

            for index in 0..count {
                let source_x = (column + index as i64) * source_width / draw_width;
                let color = pixels
                    .get(source_y + source_x as usize)
                    .copied()
                    .unwrap_or(0);
                buffer[index] = rgb565_to_u32(color);
            }

            platform.write_rect(
                draw_x + column as i32,
                draw_y + row as i32,
                count as i32,
                1,
                &buffer[..count],
            );

            column += count as i64;
        }
    }
}

/// Рисует поверхность 1:1, обрезая её прямоугольником `clip`.
///
/// Браузер декодирует картинку сразу в нужный размер, поэтому при
/// отрисовке достаточно скопировать видимую часть. Обрезка не даёт
/// изображению выйти за пределы окна при прокрутке страницы.
#[allow(clippy::too_many_arguments)]
pub fn blit_clipped(
    platform: &mut dyn Platform,
    surface: &Surface,
    x: i32,
    y: i32,
    clip_x: i32,
    clip_y: i32,
    clip_width: i32,
    clip_height: i32,
) {
    if clip_width <= 0 || clip_height <= 0 || surface.width == 0 || surface.height == 0 {
        return;
    }

    let start_x = x.max(clip_x);
    let start_y = y.max(clip_y);
    let end_x = (x + surface.width as i32).min(clip_x + clip_width);
    let end_y = (y + surface.height as i32).min(clip_y + clip_height);

    if end_x <= start_x || end_y <= start_y {
        return;
    }

    let stride = surface.width as usize;
    let count = (end_x - start_x) as usize;
    let pixels = surface.pixels();
    let mut buffer = [0u32; BLIT_CHUNK];

    for row in start_y..end_y {
        let source_row = (row - y) as usize * stride;
        let source_start = source_row + (start_x - x) as usize;
        let mut column = 0usize;

        while column < count {
            let take = (count - column).min(BLIT_CHUNK);

            for index in 0..take {
                buffer[index] = rgb565_to_u32(
                    pixels
                        .get(source_start + column + index)
                        .copied()
                        .unwrap_or(0),
                );
            }

            platform.write_rect(
                start_x + column as i32,
                row,
                take as i32,
                1,
                &buffer[..take],
            );

            column += take;
        }
    }
}

/// Источник байт для декодера.
trait Input {
    fn read_byte(&mut self) -> Result<u8, &'static [u8]>;

    fn read_exact(&mut self, out: &mut [u8]) -> Result<(), &'static [u8]> {
        for byte in out.iter_mut() {
            *byte = self.read_byte()?;
        }

        Ok(())
    }

    fn skip(&mut self, length: u64) -> Result<(), &'static [u8]>;

    /// Абсолютная позиция следующего байта.
    fn position(&self) -> u64;

    /// Платформа нужна только для буфера чересстрочного PNG.
    fn platform(&mut self) -> Option<&mut dyn Platform> {
        None
    }
}

/// Читает файл кусками с произвольным смещением.
struct FileInput<'a> {
    platform: &'a mut dyn Platform,
    name: &'a [u8],
    offset: u64,
    size: u64,
    buffer: [u8; FILE_CHUNK],
    position: usize,
    length: usize,
}

impl<'a> FileInput<'a> {
    fn new(platform: &'a mut dyn Platform, name: &'a [u8]) -> Result<Self, &'static [u8]> {
        let size = platform.file_size(name)?;
        Ok(Self {
            platform,
            name,
            offset: 0,
            size,
            buffer: [0; FILE_CHUNK],
            position: 0,
            length: 0,
        })
    }

    fn available(&self) -> usize {
        self.length.saturating_sub(self.position)
    }

    /// Абсолютная позиция в файле следующего байта.
    fn position(&self) -> u64 {
        self.offset - self.available() as u64
    }

    fn refill(&mut self) -> Result<(), &'static [u8]> {
        if self.offset >= self.size {
            self.position = 0;
            self.length = 0;
            return Ok(());
        }

        let want = FILE_CHUNK.min((self.size - self.offset) as usize);
        let count = self
            .platform
            .read_file_range(self.name, self.offset, &mut self.buffer[..want])?;

        if count == 0 {
            return Err(tr(Text::ImgUnexpectedFileEnd));
        }

        self.position = 0;
        self.length = count;
        self.offset += count as u64;
        Ok(())
    }

}

impl Input for FileInput<'_> {
    fn read_byte(&mut self) -> Result<u8, &'static [u8]> {
        if self.position >= self.length {
            self.refill()?;

            if self.length == 0 {
                return Err(tr(Text::ImgUnexpectedFileEnd));
            }
        }

        let byte = self.buffer[self.position];
        self.position += 1;
        Ok(byte)
    }

    fn skip(&mut self, length: u64) -> Result<(), &'static [u8]> {
        let available = self.available() as u64;

        if length <= available {
            self.position += length as usize;
            return Ok(());
        }

        let rest = length - available;
        self.position = self.length;

        if rest > self.size.saturating_sub(self.offset) {
            return Err(tr(Text::ImgUnexpectedFileEnd));
        }

        self.offset += rest;
        Ok(())
    }

    fn position(&self) -> u64 {
        FileInput::position(self)
    }

    fn platform(&mut self) -> Option<&mut dyn Platform> {
        Some(&mut *self.platform)
    }
}

/// Читает изображение из уже загруженного буфера в памяти.
///
/// Используется браузером: картинки приходят по сети и не являются
/// файлами, поэтому общий декодер работает поверх [`Input`].
struct MemoryInput<'a> {
    data: &'a [u8],
    position: usize,
    platform: Option<&'a mut dyn Platform>,
}

impl<'a> MemoryInput<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            platform: None,
        }
    }

    fn with_platform(data: &'a [u8], platform: &'a mut dyn Platform) -> Self {
        Self {
            data,
            position: 0,
            platform: Some(platform),
        }
    }
}

impl Input for MemoryInput<'_> {
    fn read_byte(&mut self) -> Result<u8, &'static [u8]> {
        let byte = self
            .data
            .get(self.position)
            .copied()
            .ok_or(tr(Text::ImgUnexpectedFileEnd))?;
        self.position += 1;
        Ok(byte)
    }

    fn skip(&mut self, length: u64) -> Result<(), &'static [u8]> {
        let next = (self.position as u64)
            .checked_add(length)
            .ok_or(tr(Text::ImgUnexpectedFileEnd))?;

        if next > self.data.len() as u64 {
            return Err(tr(Text::ImgUnexpectedFileEnd));
        }

        self.position = next as usize;
        Ok(())
    }

    fn position(&self) -> u64 {
        self.position as u64
    }

    fn platform(&mut self) -> Option<&mut dyn Platform> {
        match self.platform.take() {
            Some(platform) => Some(platform),
            None => None,
        }
    }
}

fn read_u32_be(input: &mut dyn Input) -> Result<u32, &'static [u8]> {
    let mut bytes = [0u8; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

fn read_u32_le(input: &mut dyn Input) -> Result<u32, &'static [u8]> {
    let mut bytes = [0u8; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u16_le(input: &mut dyn Input) -> Result<u16, &'static [u8]> {
    let mut bytes = [0u8; 2];
    input.read_exact(&mut bytes)?;
    Ok(u16::from_le_bytes(bytes))
}

// ---------------------------------------------------------------------------
// PNG
// ---------------------------------------------------------------------------

/// Заголовок PNG и палитра.
#[derive(Clone, Copy)]
struct PngHeader {
    width: u32,
    height: u32,
    depth: u8,
    color: u8,
    interlaced: bool,
    palette: [u8; 768],
    palette_len: usize,
    /// Прозрачность индексов палитры из чанка tRNS.
    transparency: [u8; 256],
    transparency_len: usize,
    /// Цветовой ключ tRNS для grayscale/RGB (сырые значения сэмплов).
    transparent_key: [u16; 3],
    has_transparent_key: bool,
}

impl PngHeader {
    fn channels(&self) -> usize {
        match self.color {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 0,
        }
    }

    fn row_bytes(&self) -> Result<usize, &'static [u8]> {
        let bits = self.width as usize * self.channels() * self.depth as usize;
        let bytes = bits.div_ceil(8);

        if bytes == 0 || bytes > MAX_ROW_BYTES {
            Err(tr(Text::ImgTooLarge))
        } else {
            Ok(bytes)
        }
    }

    fn filter_bytes(&self) -> usize {
        self.channels() * self.depth as usize / 8
    }
}

/// Отдаёт распакованные байты IDAT.
struct PngInput<'a> {
    file: &'a mut dyn Input,
    remaining: u32,
    started: bool,
    /// Буфер исходного размера для чересстрочного PNG.
    source: Option<Surface>,
}

impl<'a> PngInput<'a> {
    fn new(input: &'a mut dyn Input) -> Result<(Self, PngHeader), &'static [u8]> {
        // `read_png_header` останавливается на первом байте данных IDAT,
        // поэтому повторно пропускать смещение не нужно.
        let (header, _idat_offset, idat_length) = read_png_header(input)?;

        // Для Adam7 нужен полный буфер исходного размера: проходы идут
        // не в порядке строк, поэтому собрать изображение построчно
        // без такого буфера нельзя.
        let source = if header.interlaced {
            let platform = input
                .platform()
                .ok_or(&tr(Text::ImgInterlacedMemory)[..])?;
            Some(
                Surface::allocate(platform, header.width, header.height)
                    .ok_or(&tr(Text::ImgInterlacedMemory)[..])?,
            )
        } else {
            None
        };

        Ok((
            Self {
                file: input,
                remaining: idat_length,
                // Заголовок IDAT уже прочитан: при переходе к
                // следующему чанку нужно пропустить его CRC.
                started: true,
                source,
            },
            header,
        ))
    }
}

/// Читает IHDR/tRNS/PLTE и возвращает смещение и длину первого IDAT.
fn read_png_header(
    input: &mut dyn Input,
) -> Result<(PngHeader, u64, u32), &'static [u8]> {
        let mut signature = [0u8; 8];
        input.read_exact(&mut signature)?;

        if signature != *b"\x89PNG\r\n\x1a\n" {
            return Err(tr(Text::ImgNotPng));
        }

        let mut header = PngHeader {
            width: 0,
            height: 0,
            depth: 0,
            color: 0,
            interlaced: false,
            palette: [0; 768],
            palette_len: 0,
            transparency: [0; 256],
            transparency_len: 0,
            transparent_key: [0; 3],
            has_transparent_key: false,
        };
        let mut have_header = false;

        loop {
            let length = read_u32_be(input)?;
            let mut kind = [0u8; 4];
            input.read_exact(&mut kind)?;

            if length > 64 * 1024 * 1024 {
                return Err(tr(Text::ImgPngChunk));
            }

            if &kind == b"IHDR" {
                if length != 13 {
                    return Err(tr(Text::ImgPngHeader));
                }

                let mut data = [0u8; 13];
                input.read_exact(&mut data)?;
                header.width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                header.height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                header.depth = data[8];
                header.color = data[9];

                if data[10] != 0 || data[11] != 0 || data[12] > 1 {
                    return Err(tr(Text::ImgPngCompressedHeader));
                }

                header.interlaced = data[12] == 1;

                let valid = matches!(
                    (header.color, header.depth),
                    (0, 1 | 2 | 4 | 8 | 16)
                        | (2, 8 | 16)
                        | (3, 1 | 2 | 4 | 8)
                        | (4, 8 | 16)
                        | (6, 8 | 16)
                );

                if !valid {
                    return Err(tr(Text::ImgPngFormat));
                }

                have_header = true;
                input.skip(4)?;
            } else if &kind == b"PLTE" {
                let count = length.min(768) as usize;
                input.read_exact(&mut header.palette[..count])?;
                header.palette_len = count / 3;
                input.skip(length as u64 - count as u64 + 4)?;
            } else if &kind == b"tRNS" {
                if header.color == 3 {
                    let count = length.min(256) as usize;
                    input.read_exact(&mut header.transparency[..count])?;
                    header.transparency_len = count;
                    input.skip(length as u64 - count as u64 + 4)?;
                } else if header.color == 0 && length >= 2 {
                    let mut key = [0u8; 2];
                    input.read_exact(&mut key)?;
                    header.transparent_key[0] = u16::from_be_bytes(key);
                    header.has_transparent_key = true;
                    input.skip(length as u64 - 2 + 4)?;
                } else if header.color == 2 && length >= 6 {
                    let mut key = [0u8; 6];
                    input.read_exact(&mut key)?;
                    header.transparent_key = [
                        u16::from_be_bytes([key[0], key[1]]),
                        u16::from_be_bytes([key[2], key[3]]),
                        u16::from_be_bytes([key[4], key[5]]),
                    ];
                    header.has_transparent_key = true;
                    input.skip(length as u64 - 6 + 4)?;
                } else {
                    input.skip(length as u64 + 4)?;
                }
            } else if &kind == b"IDAT" {
                if !have_header {
                    return Err(tr(Text::ImgPngNoHeader));
                }

                return Ok((header, input.position(), length));
            } else if &kind == b"IEND" {
                return Err(tr(Text::ImgPngNoData));
            } else {
                input.skip(length as u64 + 4)?;
            }
        }
}

impl Input for PngInput<'_> {
    fn read_byte(&mut self) -> Result<u8, &'static [u8]> {
        if self.remaining == 0 {
            if self.started {
                self.file.skip(4)?;
                self.started = false;
            }

            loop {
                let length = read_u32_be(self.file)?;
                let mut kind = [0u8; 4];
                self.file.read_exact(&mut kind)?;

                if &kind == b"IDAT" {
                    self.remaining = length;
                    self.started = true;

                    if length > 0 {
                        break;
                    }

                    // Пустой IDAT допустим по спецификации: пропускаем
                    // его CRC и сразу читаем следующий чанк.
                    self.file.skip(4)?;
                    self.started = false;
                } else if &kind == b"IEND" {
                    return Err(tr(Text::ImgUnexpectedPngEnd));
                } else {
                    self.file.skip(length as u64 + 4)?;
                }
            }
        }

        let byte = self.file.read_byte()?;
        self.remaining -= 1;
        Ok(byte)
    }

    fn skip(&mut self, length: u64) -> Result<(), &'static [u8]> {
        let mut remaining = length;

        while remaining > 0 {
            self.read_byte()?;
            remaining -= 1;
        }

        Ok(())
    }

    fn position(&self) -> u64 {
        self.file.position()
    }

    fn platform(&mut self) -> Option<&mut dyn Platform> {
        self.file.platform()
    }
}

fn decode_png(
    input: &mut dyn Input,
    surface: &mut Surface,
    scale: Scale,
) -> Result<(), &'static [u8]> {
    let (mut png, header) = PngInput::new(input)?;
    let row_bytes = header.row_bytes()?;
    validate_size(header.width, header.height, row_bytes)?;

    if header.interlaced {
        let source = match png.source.take() {
            Some(source) => source,
            None => return Err(tr(Text::ImgInterlacedMemory)),
        };
        return decode_png_interlaced(&mut png, &header, surface, scale, source);
    }

    let (current, previous) = row_buffers();
    let current = &mut current[..row_bytes];
    let previous = &mut previous[..row_bytes];
    previous.fill(0);

    let mut deflate = Deflate::new(&mut png)?;
    let (crop_x, crop_y, crop_width, crop_height) = crop_rect(
        header.width,
        header.height,
        surface.width,
        surface.height,
        scale,
    );
    let mut last_row = -1i64;

    for y in 0..header.height {
        let filter = deflate.next_byte()?;

        for byte in current.iter_mut() {
            *byte = deflate.next_byte()?;
        }

        unfilter(current, previous, filter, header.filter_bytes().max(1));
        let _ = previous.copy_from_slice(current);

        if y < crop_y || y >= crop_y + crop_height {
            continue;
        }

        let destination_row =
            ((y - crop_y) as u64 * surface.height as u64 / crop_height as u64) as i64;

        if destination_row > last_row {
            let start = (last_row + 1).max(0);

            for row in start..=destination_row {
                paint_png_row(
                    surface,
                    row as u32,
                    &header,
                    current,
                    crop_x,
                    crop_width,
                );
            }

            last_row = destination_row;
        }
    }

    while last_row + 1 < surface.height as i64 {
        last_row += 1;
        paint_png_row(
            surface,
            last_row as u32,
            &header,
            current,
            crop_x,
            crop_width,
        );
    }

    Ok(())
}

/// Размер прохода Adam7 по одной оси.
fn pass_size(total: u32, start: u32, step: u32) -> u32 {
    if total <= start {
        0
    } else {
        (total - start).div_ceil(step)
    }
}

/// Число байт строки прохода Adam7.
fn pass_row_bytes(header: &PngHeader, width: u32) -> usize {
    (width as usize * header.channels() * header.depth as usize).div_ceil(8)
}

/// Декодирует чересстрочный PNG (Adam7).
///
/// Проходы идут не по строкам экрана, поэтому сначала изображение
/// собирается в полный буфер исходного размера, а затем масштабируется
/// в целевую поверхность. Для очень больших картинок памяти может не
/// хватить — тогда возвращается понятная ошибка.
fn decode_png_interlaced(
    png: &mut PngInput<'_>,
    header: &PngHeader,
    surface: &mut Surface,
    scale: Scale,
    mut source: Surface,
) -> Result<(), &'static [u8]> {
    const PASSES: [(u32, u32, u32, u32); 7] = [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];

    let mut deflate = Deflate::new(png)?;
    let filter_bytes = header.filter_bytes().max(1);

    for (x_start, y_start, x_step, y_step) in PASSES {
        let pass_width = pass_size(header.width, x_start, x_step);
        let pass_height = pass_size(header.height, y_start, y_step);

        if pass_width == 0 || pass_height == 0 {
            continue;
        }

        let row_bytes = pass_row_bytes(header, pass_width);

        if row_bytes == 0 || row_bytes > MAX_ROW_BYTES {
            return Err(tr(Text::ImgTooLarge));
        }

        let (current, previous) = row_buffers();
        let current = &mut current[..row_bytes];
        let previous = &mut previous[..row_bytes];
        previous.fill(0);

        for row_index in 0..pass_height {
            let filter = deflate.next_byte()?;

            for byte in current.iter_mut() {
                *byte = deflate.next_byte()?;
            }

            unfilter(current, previous, filter, filter_bytes);

            let source_y = y_start + row_index * y_step;

            for column in 0..pass_width {
                let source_x = x_start + column * x_step;
                let color = png_pixel(header, current, column);
                source.set_pixel(source_x, source_y, color);
            }

            previous.copy_from_slice(current);
        }
    }

    // Вписываем собранное изображение в целевую поверхность.
    let (crop_x, crop_y, crop_width, crop_height) = crop_rect(
        header.width,
        header.height,
        surface.width,
        surface.height,
        scale,
    );
    let source_width = source.width as usize;
    let source_pixels = source.pixels();
    let target_width = surface.width;
    let target_height = surface.height;
    let target_pixels = surface.pixels_mut();

    for y in 0..target_height {
        let source_y = crop_y + (y as u64 * crop_height as u64 / target_height as u64) as u32;
        let target_row = y as usize * target_width as usize;

        for x in 0..target_width {
            let source_x =
                crop_x + (x as u64 * crop_width as u64 / target_width as u64) as u32;
            let color = source_pixels
                .get(source_y as usize * source_width + source_x as usize)
                .copied()
                .unwrap_or(0);

            if let Some(pixel) = target_pixels.get_mut(target_row + x as usize) {
                *pixel = color;
            }
        }
    }

    Ok(())
}

fn paint_png_row(
    surface: &mut Surface,
    destination_row: u32,
    header: &PngHeader,
    row: &[u8],
    crop_x: u32,
    crop_width: u32,
) {
    let target_width = surface.width;
    let offset = destination_row as usize * target_width as usize;
    let pixels = surface.pixels_mut();

    for x in 0..target_width {
        let source_x = crop_x + (x as u64 * crop_width as u64 / target_width as u64) as u32;
        let color = png_pixel(header, row, source_x);

        if let Some(pixel) = pixels.get_mut(offset + x as usize) {
            *pixel = color;
        }
    }
}

fn png_pixel(header: &PngHeader, row: &[u8], x: u32) -> u16 {
    let depth = header.depth as usize;
    let channels = header.channels();

    let (red, green, blue, alpha) = match header.color {
        0 => {
            let raw = sample_raw(row, x, 0, channels, depth);

            if header.has_transparent_key && raw == header.transparent_key[0] as u32 {
                (0, 0, 0, 0)
            } else {
                let value = sample_component(row, x, 0, channels, depth);
                let gray = scale_sample(value, depth);
                (gray, gray, gray, 255)
            }
        }
        2 => {
            let raw_red = sample_raw(row, x, 0, channels, depth);
            let raw_green = sample_raw(row, x, 1, channels, depth);
            let raw_blue = sample_raw(row, x, 2, channels, depth);

            if header.has_transparent_key
                && raw_red == header.transparent_key[0] as u32
                && raw_green == header.transparent_key[1] as u32
                && raw_blue == header.transparent_key[2] as u32
            {
                (0, 0, 0, 0)
            } else {
                let red = sample_component(row, x, 0, channels, depth);
                let green = sample_component(row, x, 1, channels, depth);
                let blue = sample_component(row, x, 2, channels, depth);
                (
                    scale_sample(red, depth),
                    scale_sample(green, depth),
                    scale_sample(blue, depth),
                    255,
                )
            }
        }
        3 => {
            let index = packed_sample(row, x, depth) as usize;

            if index < header.palette_len {
                let alpha = if index < header.transparency_len {
                    header.transparency[index]
                } else {
                    255
                };
                (
                    header.palette[index * 3],
                    header.palette[index * 3 + 1],
                    header.palette[index * 3 + 2],
                    alpha,
                )
            } else {
                (0, 0, 0, 0)
            }
        }
        4 => {
            let value = sample_component(row, x, 0, channels, depth);
            let gray = scale_sample(value, depth);
            let alpha = scale_sample(
                sample_component(row, x, 1, channels, depth),
                depth,
            );
            (gray, gray, gray, alpha)
        }
        _ => {
            let red = sample_component(row, x, 0, channels, depth);
            let green = sample_component(row, x, 1, channels, depth);
            let blue = sample_component(row, x, 2, channels, depth);
            let alpha = scale_sample(
                sample_component(row, x, 3, channels, depth),
                depth,
            );
            (
                scale_sample(red, depth),
                scale_sample(green, depth),
                scale_sample(blue, depth),
                alpha,
            )
        }
    };

    // Прозрачные пиксели смешиваем с чёрным фоном pview и рабочего стола.
    let red = (red as u16 * alpha as u16 / 255) as u8;
    let green = (green as u16 * alpha as u16 / 255) as u8;
    let blue = (blue as u16 * alpha as u16 / 255) as u8;
    rgb565(red, green, blue)
}

/// Сырое значение сэмпла без приведения к 8 битам.
fn sample_raw(row: &[u8], x: u32, channel: usize, channels: usize, depth: usize) -> u32 {
    if depth < 8 {
        return packed_sample(row, x, depth) as u32;
    }

    let index = x as usize * channels * (depth / 8) + channel * (depth / 8);

    if depth == 16 {
        let high = row.get(index).copied().unwrap_or(0) as u32;
        let low = row.get(index + 1).copied().unwrap_or(0) as u32;
        (high << 8) | low
    } else {
        row.get(index).copied().unwrap_or(0) as u32
    }
}

fn sample_component(row: &[u8], x: u32, channel: usize, channels: usize, depth: usize) -> u32 {
    if depth < 8 {
        return packed_sample(row, x, depth) as u32;
    }

    let index = x as usize * channels * (depth / 8) + channel * (depth / 8);

    if depth == 16 {
        row.get(index).copied().unwrap_or(0) as u32
    } else {
        row.get(index).copied().unwrap_or(0) as u32
    }
}

fn packed_sample(row: &[u8], x: u32, depth: usize) -> u8 {
    let bit = x as usize * depth;
    let byte = row.get(bit / 8).copied().unwrap_or(0);
    let shift = 8 - depth - (bit % 8);
    (byte >> shift) & ((1u16 << depth) - 1) as u8
}

fn scale_sample(value: u32, depth: usize) -> u8 {
    match depth {
        16 => value as u8,
        8 => value as u8,
        4 => (value * 17) as u8,
        2 => (value * 85) as u8,
        1 => (value * 255) as u8,
        _ => value as u8,
    }
}

fn unfilter(row: &mut [u8], previous: &[u8], filter: u8, bytes_per_pixel: usize) {
    for index in 0..row.len() {
        let left = if index >= bytes_per_pixel {
            row[index - bytes_per_pixel]
        } else {
            0
        };
        let up = previous[index];
        let up_left = if index >= bytes_per_pixel {
            previous[index - bytes_per_pixel]
        } else {
            0
        };

        row[index] = match filter {
            0 => row[index],
            1 => row[index].wrapping_add(left),
            2 => row[index].wrapping_add(up),
            3 => row[index].wrapping_add(((left as u16 + up as u16) / 2) as u8),
            4 => row[index].wrapping_add(paeth(left, up, up_left)),
            _ => row[index],
        };
    }
}

fn paeth(left: u8, up: u8, up_left: u8) -> u8 {
    let left = left as i32;
    let up = up as i32;
    let up_left = up_left as i32;
    let estimate = left + up - up_left;
    let distance_left = (estimate - left).abs();
    let distance_up = (estimate - up).abs();
    let distance_up_left = (estimate - up_left).abs();

    if distance_left <= distance_up && distance_left <= distance_up_left {
        left as u8
    } else if distance_up <= distance_up_left {
        up as u8
    } else {
        up_left as u8
    }
}

// ---------------------------------------------------------------------------
// GIF
// ---------------------------------------------------------------------------

/// MAC-адрес палитры GIF: до 256 цветов RGB.
struct GifPalette {
    colors: [[u8; 3]; 256],
    len: usize,
}

impl GifPalette {
    const EMPTY: Self = Self {
        colors: [[0; 3]; 256],
        len: 0,
    };
}

fn read_gif_palette(input: &mut dyn Input, count: usize) -> Result<GifPalette, &'static [u8]> {
    let mut palette = GifPalette::EMPTY;
    palette.len = count.min(256);

    for entry in palette.colors.iter_mut().take(palette.len) {
        let mut rgb = [0u8; 3];
        input.read_exact(&mut rgb)?;
        *entry = rgb;
    }

    Ok(palette)
}

/// Пропускает цепочку под-блоков GIF до нулевого размера.
fn skip_gif_sub_blocks(input: &mut dyn Input) -> Result<(), &'static [u8]> {
    loop {
        let length = input.read_byte()?;
        if length == 0 {
            return Ok(());
        }
        input.skip(length as u64)?;
    }
}

/// Читает биты LZW из цепочки под-блоков GIF (младший бит первым).
struct GifBits<'a> {
    input: &'a mut dyn Input,
    remaining: u8,
    finished: bool,
    buffer: u32,
    bits: u8,
}

impl<'a> GifBits<'a> {
    fn new(input: &'a mut dyn Input) -> Self {
        Self {
            input,
            remaining: 0,
            finished: false,
            buffer: 0,
            bits: 0,
        }
    }

    fn next_byte(&mut self) -> Result<u8, &'static [u8]> {
        loop {
            if self.remaining > 0 {
                self.remaining -= 1;
                return self.input.read_byte();
            }

            if self.finished {
                return Err(tr(Text::ImgUnexpectedFileEnd));
            }

            let length = self.input.read_byte()?;

            if length == 0 {
                self.finished = true;
                return Err(tr(Text::ImgUnexpectedFileEnd));
            }

            self.remaining = length;
        }
    }

    fn read(&mut self, count: u8) -> Result<u16, &'static [u8]> {
        while self.bits < count {
            self.buffer |= (self.next_byte()? as u32) << self.bits;
            self.bits += 8;
        }

        let value = (self.buffer & ((1u32 << count) - 1)) as u16;
        self.buffer >>= count;
        self.bits -= count;
        Ok(value)
    }
}

/// Выдаёт первый символ строки LZW-кода.
fn gif_first(code: u16, clear: u16, prefix: &[u16; 4096]) -> u8 {
    let mut current = code;

    while current >= clear {
        current = prefix[current as usize];
    }

    current as u8
}

/// Декодирует LZW-данные одного кадра GIF в `source`.
#[allow(clippy::too_many_arguments)]
fn decode_gif_lzw(
    input: &mut dyn Input,
    image_width: u32,
    image_height: u32,
    interlaced: bool,
    palette: &GifPalette,
    transparent: Option<u8>,
    source: &mut Surface,
    left: u32,
    top: u32,
) -> Result<(), &'static [u8]> {
    let minimum = input.read_byte()?;

    if !(1..=11).contains(&minimum) {
        return Err(tr(Text::ImgFormat));
    }

    let clear = 1u16 << minimum;
    let end = clear + 1;
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut next = end + 1;
    let mut code_size = minimum + 1;
    let mut previous: Option<u16> = None;
    let mut bits = GifBits::new(input);
    let total = image_width as usize * image_height as usize;
    let mut emitted = 0usize;
    let mut stack = [0u8; 4096];

    while emitted < total {
        let code = bits.read(code_size)?;

        if code == clear {
            next = end + 1;
            code_size = minimum + 1;
            previous = None;
            continue;
        }

        if code == end {
            break;
        }

        let (first, length) = if (code as usize) < next as usize {
            // Известный код: разворачиваем строку через prefix.
            let mut current = code;
            let mut length = 0usize;

            while current >= clear {
                if length >= stack.len() {
                    return Err(tr(Text::ImgFormat));
                }
                stack[length] = suffix[current as usize];
                length += 1;
                current = prefix[current as usize];
            }

            if length >= stack.len() {
                return Err(tr(Text::ImgFormat));
            }
            stack[length] = current as u8;
            length += 1;
            (current as u8, length)
        } else if code as usize == next as usize && previous.is_some() {
            // Случай KwKwK: последняя строка плюс её первый символ.
            let previous = previous.unwrap();
            let first = gif_first(previous, clear, &prefix);
            let mut current = previous;
            let mut length = 0usize;

            while current >= clear {
                if length >= stack.len() {
                    return Err(tr(Text::ImgFormat));
                }
                stack[length] = suffix[current as usize];
                length += 1;
                current = prefix[current as usize];
            }

            if length + 1 >= stack.len() {
                return Err(tr(Text::ImgFormat));
            }
            stack[length] = current as u8;
            length += 1;
            stack[length] = first;
            length += 1;
            (first, length)
        } else {
            return Err(tr(Text::ImgFormat));
        };

        // Выводим строку в обратном порядке (stack хранит её с конца).
        for index in (0..length).rev() {
            if emitted >= total {
                break;
            }

            let column = (emitted % image_width as usize) as u32;
            let row_index = (emitted / image_width as usize) as u32;
            let row = if interlaced {
                gif_interlaced_row(row_index, image_height)
            } else {
                row_index
            };
            let index = stack[index];

            if transparent != Some(index) && (index as usize) < palette.len {
                let rgb = palette.colors[index as usize];
                let color = rgb565(rgb[0], rgb[1], rgb[2]);
                source.set_pixel(left + column, top + row, color);
            }

            emitted += 1;
        }

        if previous.is_some() && (next as usize) < prefix.len() {
            prefix[next as usize] = previous.unwrap();
            suffix[next as usize] = first;
            next += 1;

            if next as u32 == (1u32 << code_size) && code_size < 12 {
                code_size += 1;
            }
        }

        previous = Some(code);
    }

    Ok(())
}

/// Переводит номер строки в потоке интерлейсного GIF в номер строки кадра.
fn gif_interlaced_row(index: u32, height: u32) -> u32 {
    const STARTS: [u32; 4] = [0, 4, 2, 1];
    const STEPS: [u32; 4] = [8, 8, 4, 2];
    let mut remaining = index;

    for pass in 0..4 {
        let start = STARTS[pass];
        if height <= start {
            continue;
        }

        let count = (height - start).div_ceil(STEPS[pass]);
        if remaining < count {
            return start + remaining * STEPS[pass];
        }
        remaining -= count;
    }

    height.saturating_sub(1)
}

/// Читает заголовок GIF и глобальную палитру.
fn read_gif_header(
    input: &mut dyn Input,
) -> Result<(u32, u32, GifPalette), &'static [u8]> {
    let mut signature = [0u8; 6];
    input.read_exact(&mut signature)?;

    if &signature[..4] != b"GIF8" {
        return Err(tr(Text::ImgFormat));
    }

    let width = read_u16_le(input)? as u32;
    let height = read_u16_le(input)? as u32;
    let packed = input.read_byte()?;
    let _background = input.read_byte()?;
    let _aspect = input.read_byte()?;

    let palette = if packed & 0x80 != 0 {
        let count = 1usize << ((packed & 0x07) as usize + 1);
        read_gif_palette(input, count)?
    } else {
        GifPalette::EMPTY
    };

    Ok((width, height, palette))
}

/// Декодирует первый кадр GIF в `surface`.
fn decode_gif(
    input: &mut dyn Input,
    surface: &mut Surface,
    scale: Scale,
) -> Result<(), &'static [u8]> {
    let (screen_width, screen_height, global_palette) = read_gif_header(input)?;
    validate_size(screen_width, screen_height, screen_width as usize * 3)?;

    let mut transparent = None;

    loop {
        let introducer = input.read_byte()?;

        match introducer {
            // Расширение: графическое управление, комментарий, приложение.
            0x21 => {
                let label = input.read_byte()?;

                if label == 0xF9 {
                    let length = input.read_byte()?;

                    if length >= 4 {
                        let mut data = [0u8; 4];
                        input.read_exact(&mut data)?;
                        if length > 4 {
                            input.skip((length - 4) as u64)?;
                        }
                        transparent = if data[0] & 0x01 != 0 {
                            Some(data[3])
                        } else {
                            None
                        };
                        let terminator = input.read_byte()?;
                        if terminator != 0 {
                            return Err(tr(Text::ImgFormat));
                        }
                    } else {
                        input.skip(length as u64)?;
                        skip_gif_sub_blocks(input)?;
                    }
                } else {
                    skip_gif_sub_blocks(input)?;
                }
            }
            // Описание изображения.
            0x2C => {
                let left = read_u16_le(input)? as u32;
                let top = read_u16_le(input)? as u32;
                let image_width = read_u16_le(input)? as u32;
                let image_height = read_u16_le(input)? as u32;
                let packed = input.read_byte()?;

                if image_width == 0 || image_height == 0 {
                    return Err(tr(Text::ImgTooLarge));
                }

                let palette = if packed & 0x80 != 0 {
                    let count = 1usize << ((packed & 0x07) as usize + 1);
                    read_gif_palette(input, count)?
                } else {
                    if global_palette.len == 0 {
                        return Err(tr(Text::ImgFormat));
                    }
                    GifPalette {
                        colors: global_palette.colors,
                        len: global_palette.len,
                    }
                };

                let platform = input
                    .platform()
                    .ok_or(&tr(Text::ImgInterlacedMemory)[..])?;
                let mut source = Surface::allocate(platform, screen_width, screen_height)
                    .ok_or(&tr(Text::ImgTooLarge)[..])?;
                source.pixels_mut().fill(0);

                decode_gif_lzw(
                    input,
                    image_width,
                    image_height,
                    packed & 0x40 != 0,
                    &palette,
                    transparent,
                    &mut source,
                    left,
                    top,
                )?;

                // Вписываем логический экран в целевую поверхность.
                let (crop_x, crop_y, crop_width, crop_height) = crop_rect(
                    source.width,
                    source.height,
                    surface.width,
                    surface.height,
                    scale,
                );
                let source_width = source.width as usize;
                let source_pixels = source.pixels();
                let target_width = surface.width;
                let target_height = surface.height;
                let target_pixels = surface.pixels_mut();

                for y in 0..target_height {
                    let source_y = crop_y
                        + (y as u64 * crop_height as u64 / target_height as u64) as u32;
                    let target_row = y as usize * target_width as usize;

                    for x in 0..target_width {
                        let source_x = crop_x
                            + (x as u64 * crop_width as u64 / target_width as u64) as u32;
                        let color = source_pixels
                            .get(source_y as usize * source_width + source_x as usize)
                            .copied()
                            .unwrap_or(0);

                        if let Some(pixel) = target_pixels.get_mut(target_row + x as usize) {
                            *pixel = color;
                        }
                    }
                }

                return Ok(());
            }
            // Конец файла без изображения.
            0x3B => return Err(tr(Text::ImgFormat)),
            _ => return Err(tr(Text::ImgFormat)),
        }
    }
}

// ---------------------------------------------------------------------------
// DEFLATE / zlib
// ---------------------------------------------------------------------------

struct Bits<'a> {
    input: &'a mut dyn Input,
    buffer: u32,
    count: u8,
}

impl Bits<'_> {
    fn read(&mut self, count: u8) -> Result<u32, &'static [u8]> {
        while self.count < count {
            self.buffer |= (self.input.read_byte()? as u32) << self.count;
            self.count += 8;
        }

        let value = self.buffer & ((1u32 << count) - 1);
        self.buffer >>= count;
        self.count -= count;
        Ok(value)
    }

    fn align(&mut self) {
        self.buffer = 0;
        self.count = 0;
    }
}

#[derive(Clone, Copy)]
struct Huffman {
    counts: [u16; 16],
    symbols: [u16; 288],
}

impl Default for Huffman {
    fn default() -> Self {
        Self {
            counts: [0; 16],
            symbols: [0; 288],
        }
    }
}

fn build_huffman(lengths: &[u8]) -> Option<Huffman> {
    let mut table = Huffman::default();

    for &length in lengths {
        if length as usize >= table.counts.len() {
            return None;
        }

        if length > 0 {
            table.counts[length as usize] += 1;
        }
    }

    let mut offsets = [0u16; 16];

    for length in 1..15 {
        offsets[length + 1] = offsets[length] + table.counts[length];
    }

    for (symbol, &length) in lengths.iter().enumerate() {
        if length == 0 {
            continue;
        }

        let index = offsets[length as usize] as usize;

        if symbol >= table.symbols.len() || index >= table.symbols.len() {
            return None;
        }

        table.symbols[index] = symbol as u16;
        offsets[length as usize] += 1;
    }

    Some(table)
}

fn huffman_decode(table: &Huffman, bits: &mut Bits<'_>) -> Result<u16, &'static [u8]> {
    let mut code = 0u32;
    let mut first = 0u32;
    let mut index = 0usize;

    for length in 1..16 {
        code = (code << 1) | bits.read(1)?;
        let count = table.counts[length] as u32;

        if code < first + count {
            let symbol = index + (code - first) as usize;
            return table
                .symbols
                .get(symbol)
                .copied()
                .ok_or(tr(Text::ImgDeflateCode));
        }

        index += count as usize;
        first = (first + count) << 1;
    }

    Err(tr(Text::ImgDeflateCode))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Header,
    Stored(u32),
    Huffman,
    Done,
}

struct Deflate<'a> {
    bits: Bits<'a>,
    block: Block,
    final_block: bool,
    window: &'static mut [u8],
    window_position: usize,
    have: usize,
    literal: Huffman,
    distance: Huffman,
    copy_remaining: u16,
    copy_distance: usize,
}

impl<'a> Deflate<'a> {
    fn new(input: &'a mut dyn Input) -> Result<Self, &'static [u8]> {
        let mut header = [0u8; 2];
        input.read_exact(&mut header)?;

        if header[0] & 0x0f != 8 || (header[0] >> 4) > 7 {
            return Err(tr(Text::ImgZlibStream));
        }

        if ((header[0] as u16) << 8 | header[1] as u16) % 31 != 0 || header[1] & 0x20 != 0 {
            return Err(tr(Text::ImgZlibHeader));
        }

        Ok(Self {
            bits: Bits {
                input,
                buffer: 0,
                count: 0,
            },
            block: Block::Header,
            final_block: false,
            window: inflate_window(),
            window_position: 0,
            have: 0,
            literal: Huffman::default(),
            distance: Huffman::default(),
            copy_remaining: 0,
            copy_distance: 0,
        })
    }

    fn emit(&mut self, byte: u8) {
        self.window[self.window_position] = byte;
        self.window_position = (self.window_position + 1) & (WINDOW_SIZE - 1);

        if self.have < WINDOW_SIZE {
            self.have += 1;
        }
    }

    fn next_byte(&mut self) -> Result<u8, &'static [u8]> {
        loop {
            if self.copy_remaining > 0 {
                let index =
                    (self.window_position + WINDOW_SIZE - self.copy_distance) & (WINDOW_SIZE - 1);
                let byte = self.window[index];
                self.emit(byte);
                self.copy_remaining -= 1;
                return Ok(byte);
            }

            match self.block {
                Block::Header => {
                    self.final_block = self.bits.read(1)? != 0;
                    let kind = self.bits.read(2)?;

                    match kind {
                        0 => {
                            self.bits.align();
                            let mut length = [0u8; 4];
                            self.bits.input.read_exact(&mut length)?;
                            let stored_length =
                                u16::from_le_bytes([length[0], length[1]]);
                            let complement =
                                u16::from_le_bytes([length[2], length[3]]);

                            if stored_length ^ complement != 0xffff {
                                return Err(tr(Text::ImgStoredBlock));
                            }

                            self.block = Block::Stored(stored_length as u32);
                        }
                        1 => {
                            let mut literal = [0u8; 288];

                            for (index, value) in literal.iter_mut().enumerate() {
                                *value = match index {
                                    0..=143 => 8,
                                    144..=255 => 9,
                                    256..=279 => 7,
                                    _ => 8,
                                };
                            }

                            self.literal =
                                build_huffman(&literal).ok_or(tr(Text::ImgDeflateTable))?;
                            self.distance = build_huffman(&[5u8; 32])
                                .ok_or(tr(Text::ImgDeflateTable))?;
                            self.block = Block::Huffman;
                        }
                        2 => {
                            self.build_dynamic()?;
                            self.block = Block::Huffman;
                        }
                        _ => return Err(tr(Text::ImgDeflateBlock)),
                    }
                }
                Block::Stored(remaining) => {
                    if remaining == 0 {
                        self.block = if self.final_block {
                            Block::Done
                        } else {
                            Block::Header
                        };
                        continue;
                    }

                    let byte = self.bits.input.read_byte()?;
                    self.emit(byte);
                    self.block = Block::Stored(remaining - 1);
                    return Ok(byte);
                }
                Block::Huffman => {
                    let symbol = huffman_decode(&self.literal, &mut self.bits)?;

                    if symbol < 256 {
                        self.emit(symbol as u8);
                        return Ok(symbol as u8);
                    }

                    if symbol == 256 {
                        self.block = if self.final_block {
                            Block::Done
                        } else {
                            Block::Header
                        };
                        continue;
                    }

                    let (length, length_extra) = length_code(symbol)?;
                    let extra = if length_extra > 0 {
                        self.bits.read(length_extra)? as u16
                    } else {
                        0
                    };
                    let length = length + extra;
                    let distance_symbol = huffman_decode(&self.distance, &mut self.bits)?;
                    let (distance, distance_extra) = distance_code(distance_symbol)?;
                    let extra = if distance_extra > 0 {
                        self.bits.read(distance_extra)? as usize
                    } else {
                        0
                    };
                    let distance = distance as usize + extra;

                    if distance == 0 || distance > self.have {
                        return Err(tr(Text::ImgDeflateDistance));
                    }

                    self.copy_distance = distance;
                    self.copy_remaining = length;
                }
                Block::Done => return Err(tr(Text::ImgUnexpectedImageEnd)),
            }
        }
    }

    fn build_dynamic(&mut self) -> Result<(), &'static [u8]> {
        const ORDER: [usize; 19] = [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ];

        let literal_count = self.bits.read(5)? as usize + 257;
        let distance_count = self.bits.read(5)? as usize + 1;
        let code_count = self.bits.read(4)? as usize + 4;

        if literal_count > 288 || distance_count > 32 || code_count > 19 {
            return Err(tr(Text::ImgDeflateHeader));
        }

        let mut code_lengths = [0u8; 19];

        for index in 0..code_count {
            code_lengths[ORDER[index]] = self.bits.read(3)? as u8;
        }

        let code_table =
            build_huffman(&code_lengths).ok_or(tr(Text::ImgDeflateTable))?;
        let mut lengths = [0u8; 320];
        let total = literal_count + distance_count;
        let mut index = 0usize;

        while index < total {
            let symbol = huffman_decode(&code_table, &mut self.bits)?;

            match symbol {
                0..=15 => {
                    lengths[index] = symbol as u8;
                    index += 1;
                }
                16 => {
                    if index == 0 {
                        return Err(tr(Text::ImgDeflateRepeat));
                    }

                    let count = self.bits.read(2)? as usize + 3;
                    let value = lengths[index - 1];

                    for _ in 0..count {
                        if index >= total {
                            return Err(tr(Text::ImgDeflateRepeat));
                        }

                        lengths[index] = value;
                        index += 1;
                    }
                }
                17 => {
                    let count = self.bits.read(3)? as usize + 3;

                    if index + count > total {
                        return Err(tr(Text::ImgDeflateRepeat));
                    }

                    index += count;
                }
                18 => {
                    let count = self.bits.read(7)? as usize + 11;

                    if index + count > total {
                        return Err(tr(Text::ImgDeflateRepeat));
                    }

                    index += count;
                }
                _ => return Err(tr(Text::ImgDeflateRepeat)),
            }
        }

        self.literal = build_huffman(&lengths[..literal_count])
            .ok_or(tr(Text::ImgDeflateTable))?;
        self.distance = build_huffman(&lengths[literal_count..total])
            .ok_or(tr(Text::ImgDeflateTable))?;
        Ok(())
    }
}

fn length_code(symbol: u16) -> Result<(u16, u8), &'static [u8]> {
    const BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51,
        59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
    ];
    const EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4,
        4, 5, 5, 5, 5, 0,
    ];

    let index = symbol.checked_sub(257).ok_or(tr(Text::ImgDeflateLength) as &'static [u8])? as usize;

    if index >= BASE.len() {
        return Err(tr(Text::ImgDeflateLength));
    }

    Ok((BASE[index], EXTRA[index]))
}

fn distance_code(symbol: u16) -> Result<(u16, u8), &'static [u8]> {
    const BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385,
        513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385,
        24577,
    ];
    const EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9,
        10, 10, 11, 11, 12, 12, 13, 13,
    ];

    let index = symbol as usize;

    if index >= BASE.len() {
        return Err(tr(Text::ImgDeflateDistance));
    }

    Ok((BASE[index], EXTRA[index]))
}

// ---------------------------------------------------------------------------
// BMP
// ---------------------------------------------------------------------------

struct BmpHeader {
    width: u32,
    height: u32,
    depth: u16,
    top_down: bool,
    row_bytes: usize,
    /// Маски каналов для BI_BITFIELDS; 0 — использовать обычный порядок.
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    palette: [u32; 256],
    palette_len: usize,
}

fn read_bmp_header(
    platform: &mut dyn Platform,
    name: &[u8],
) -> Result<BmpHeader, &'static [u8]> {
    let mut input = FileInput::new(platform, name)?;
    read_bmp_header_from(&mut input)
}

fn read_bmp_header_from(input: &mut dyn Input) -> Result<BmpHeader, &'static [u8]> {
    let mut file_header = [0u8; 14];
    input.read_exact(&mut file_header)?;

    if &file_header[..2] != b"BM" {
        return Err(tr(Text::ImgNotBmp));
    }

    let data_offset = u32::from_le_bytes([
        file_header[10],
        file_header[11],
        file_header[12],
        file_header[13],
    ]);

    let mut dib = [0u8; 40];
    input.read_exact(&mut dib)?;
    let dib_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);

    if dib_size < 40 {
        return Err(tr(Text::ImgBmpHeader));
    }

    let width = i32::from_le_bytes([dib[4], dib[5], dib[6], dib[7]]);
    let height = i32::from_le_bytes([dib[8], dib[9], dib[10], dib[11]]);
    let depth = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let colors_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);

    if width == 0 || height == 0 {
        return Err(tr(Text::ImgBmpSize));
    }

    if !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(tr(Text::ImgBmpDepth));
    }

    // BI_RGB (0) — обычный порядок; BI_BITFIELDS (3) и
    // BI_ALPHABITFIELDS (6) задают маски каналов.
    let mask_bytes = match compression {
        0 => 0,
        3 => 12,
        6 => 16,
        _ => return Err(tr(Text::ImgBmpCompressed)),
    };

    if mask_bytes > 0 && !matches!(depth, 16 | 32) {
        return Err(tr(Text::ImgBmpBitfields));
    }

    let mut red_mask = 0u32;
    let mut green_mask = 0u32;
    let mut blue_mask = 0u32;

    if mask_bytes > 0 {
        red_mask = read_u32_le(input)?;
        green_mask = read_u32_le(input)?;
        blue_mask = read_u32_le(input)?;

        if mask_bytes == 16 {
            // Альфа-маска пока не используется: прозрачность BMP
            // трактуется как непрозрачный цвет, как и раньше.
            let _ = read_u32_le(input)?;
        }
    }

    let top_down = height < 0;
    let width = width.unsigned_abs();
    let height = height.unsigned_abs();
    let row_bytes = ((width as usize * depth as usize).div_ceil(32)) * 4;

    if row_bytes == 0 || row_bytes > MAX_ROW_BYTES {
        return Err(tr(Text::ImgTooLarge));
    }

    // Маски входят либо в DIB-заголовок (V3+), либо идут сразу за
    // 40-байтным BITMAPINFOHEADER.
    let dib_consumed = 40 + mask_bytes as u64;

    if dib_size as u64 > dib_consumed {
        input.skip(dib_size as u64 - dib_consumed)?;
    }

    let mut palette = [0u32; 256];
    let mut palette_len = 0usize;

    if depth <= 8 {
        let count = if colors_used == 0 {
            1usize << depth
        } else {
            colors_used.min(256) as usize
        };

        for entry in palette.iter_mut().take(count) {
            let mut color = [0u8; 4];
            input.read_exact(&mut color)?;
            *entry = ((color[2] as u32) << 16)
                | ((color[1] as u32) << 8)
                | color[0] as u32;
        }

        palette_len = count;
    }

    // У 40-байтного BITMAPINFOHEADER маски BI_BITFIELDS лежат уже за
    // пределами DIB, поэтому их нужно учесть отдельно.
    let external_masks = if dib_size <= 40 {
        mask_bytes as u64
    } else {
        0
    };
    let consumed = 14 + dib_size as u64 + external_masks + palette_len as u64 * 4;

    if (data_offset as u64) < consumed {
        return Err(tr(Text::ImgBmpPalette));
    }

    if data_offset as u64 > consumed {
        input.skip(data_offset as u64 - consumed)?;
    }

    Ok(BmpHeader {
        width,
        height,
        depth,
        top_down,
        row_bytes,
        red_mask,
        green_mask,
        blue_mask,
        palette,
        palette_len,
    })
}

fn decode_bmp(
    input: &mut dyn Input,
    surface: &mut Surface,
    scale: Scale,
) -> Result<(), &'static [u8]> {
    let header = read_bmp_header_from(input)?;
    validate_size(header.width, header.height, header.row_bytes)?;

    let (current, _) = row_buffers();
    let row = &mut current[..header.row_bytes];
    let (crop_x, crop_y, crop_width, crop_height) = crop_rect(
        header.width,
        header.height,
        surface.width,
        surface.height,
        scale,
    );
    let mut last_row = if header.top_down {
        -1i64
    } else {
        surface.height as i64
    };

    for stored_row in 0..header.height {
        input.read_exact(row)?;
        let source_y = if header.top_down {
            stored_row
        } else {
            header.height - 1 - stored_row
        };

        if source_y < crop_y || source_y >= crop_y + crop_height {
            continue;
        }

        let destination_row =
            ((source_y - crop_y) as u64 * surface.height as u64 / crop_height as u64) as i64;

        if header.top_down {
            if destination_row > last_row {
                for row_index in ((last_row + 1).max(0))..=destination_row {
                    paint_bmp_row(surface, row_index as u32, &header, row, crop_x, crop_width);
                }

                last_row = destination_row;
            }
        } else if destination_row < last_row {
            let end = last_row.min(surface.height as i64);

            for row_index in destination_row..end {
                paint_bmp_row(surface, row_index as u32, &header, row, crop_x, crop_width);
            }

            last_row = destination_row;
        }
    }

    if header.top_down {
        while last_row + 1 < surface.height as i64 {
            last_row += 1;
            paint_bmp_row(surface, last_row as u32, &header, row, crop_x, crop_width);
        }
    } else {
        for row_index in 0..last_row.max(0) {
            paint_bmp_row(surface, row_index as u32, &header, row, crop_x, crop_width);
        }
    }

    Ok(())
}

fn paint_bmp_row(
    surface: &mut Surface,
    destination_row: u32,
    header: &BmpHeader,
    row: &[u8],
    crop_x: u32,
    crop_width: u32,
) {
    let target_width = surface.width;
    let offset = destination_row as usize * target_width as usize;
    let pixels = surface.pixels_mut();

    for x in 0..target_width {
        let source_x = crop_x + (x as u64 * crop_width as u64 / target_width as u64) as u32;
        let color = bmp_pixel(header, row, source_x);

        if let Some(pixel) = pixels.get_mut(offset + x as usize) {
            *pixel = color;
        }
    }
}

fn bmp_pixel(header: &BmpHeader, row: &[u8], x: u32) -> u16 {
    match header.depth {
        1 => {
            let byte = row.get(x as usize / 8).copied().unwrap_or(0);
            let index = ((byte >> (7 - x % 8)) & 1) as usize;
            bmp_palette_color(header, index)
        }
        4 => {
            let byte = row.get(x as usize / 2).copied().unwrap_or(0);
            let shift = if x % 2 == 0 { 4 } else { 0 };
            let index = ((byte >> shift) & 0x0f) as usize;
            bmp_palette_color(header, index)
        }
        8 => {
            let index = row.get(x as usize).copied().unwrap_or(0) as usize;
            bmp_palette_color(header, index)
        }
        16 => {
            let index = x as usize * 2;
            let value = u16::from_le_bytes([
                row.get(index).copied().unwrap_or(0),
                row.get(index + 1).copied().unwrap_or(0),
            ]) as u32;

            if header.red_mask != 0 || header.green_mask != 0 || header.blue_mask != 0 {
                rgb565(
                    extract_mask(value, header.red_mask),
                    extract_mask(value, header.green_mask),
                    extract_mask(value, header.blue_mask),
                )
            } else {
                // BI_RGB на 16 битах задаёт RGB555 (по 5 бит на канал).
                rgb565(
                    (((value >> 10) & 0x1f) * 255 / 31) as u8,
                    (((value >> 5) & 0x1f) * 255 / 31) as u8,
                    ((value & 0x1f) * 255 / 31) as u8,
                )
            }
        }
        24 => {
            let index = x as usize * 3;
            rgb565(
                row.get(index + 2).copied().unwrap_or(0),
                row.get(index + 1).copied().unwrap_or(0),
                row.get(index).copied().unwrap_or(0),
            )
        }
        _ => {
            let index = x as usize * 4;

            if header.red_mask != 0 || header.green_mask != 0 || header.blue_mask != 0 {
                let value = u32::from_le_bytes([
                    row.get(index).copied().unwrap_or(0),
                    row.get(index + 1).copied().unwrap_or(0),
                    row.get(index + 2).copied().unwrap_or(0),
                    row.get(index + 3).copied().unwrap_or(0),
                ]);
                rgb565(
                    extract_mask(value, header.red_mask),
                    extract_mask(value, header.green_mask),
                    extract_mask(value, header.blue_mask),
                )
            } else {
                rgb565(
                    row.get(index + 2).copied().unwrap_or(0),
                    row.get(index + 1).copied().unwrap_or(0),
                    row.get(index).copied().unwrap_or(0),
                )
            }
        }
    }
}

/// Цвет палитры BMP по индексу.
fn bmp_palette_color(header: &BmpHeader, index: usize) -> u16 {
    if index < header.palette_len {
        let color = header.palette[index];
        rgb565(
            ((color >> 16) & 0xff) as u8,
            ((color >> 8) & 0xff) as u8,
            (color & 0xff) as u8,
        )
    } else {
        0
    }
}

/// Извлекает канал по маске BI_BITFIELDS и приводит его к 8 битам.
fn extract_mask(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }

    let shift = mask.trailing_zeros();
    let maximum = mask >> shift;

    if maximum == 0 {
        return 0;
    }

    let sample = (value & mask) >> shift;
    ((sample * 255 / maximum) & 0xff) as u8
}
