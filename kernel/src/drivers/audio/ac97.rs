// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Драйвер Intel AC'97 (82801AA и совместимые контроллеры).
//!
//! Устройство занимает два диапазона портов ввода-вывода:
//! микшер (BAR0) и блок bus-master DMA для PCM-вывода (BAR1). Драйвер
//! настраивает громкость и частоту 48 кГц, после чего проигрывает
//! 16-битный стерео PCM через кольцо из восьми буферов. Прерывания не
//! используются: заполненность кольца проверяется по регистру CIV, как
//! это уже сделано для сетевых драйверов.
//!
//! Поддерживается только вывод (playback). Запись со входа, MIDI и
//! аппаратный микширования нескольких потоков не реализованы.

use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};

use crate::port::{inb, inw, outb, outl, outw};
use crate::{pci, timer};

const VENDOR_INTEL: u16 = 0x8086;
const DEVICE_AC97: u16 = 0x2415;
const DEVICE_AC97_ICH2: u16 = 0x2425;
const CLASS_MULTIMEDIA: u8 = 0x04;
const SUBCLASS_AUDIO: u8 = 0x01;

/// Частота PCM-вывода.
pub const SAMPLE_RATE: u32 = 48_000;

// Регистры микшера (Native Audio Mixer).
const NAM_MASTER_VOLUME: u16 = 0x02;
const NAM_PCM_OUT_VOLUME: u16 = 0x18;
const NAM_PCM_DAC_RATE: u16 = 0x2C;

// Регистры bus master для PCM-вывода. Блоки PI/PO/MC идут подряд
// с шагом 0x10, поэтому у PO все смещения на 0x10 больше, чем у PI.
const PO_BDBAR: u16 = 0x10;
const PO_CIV: u16 = 0x14;
const PO_LVI: u16 = 0x15;
const PO_SR: u16 = 0x16;
const PO_PICB: u16 = 0x18;
const PO_CR: u16 = 0x1B;

const CR_RPBM: u8 = 0x01;
const CR_RR: u8 = 0x02;
/// Все биты состояния: запись единицы сбрасывает их.
const SR_ALL: u16 = 0x1F;
/// Контроллер остановлен.
const SR_DCH: u16 = 0x01;
/// Доигран последний разрешённый буфер.
const SR_LVBI: u16 = 0x08;

/// Размер списка дескрипторов, который поддерживает контроллер.
const BDL_ENTRIES: usize = 32;
/// Сколько буферов держим в работе одновременно.
const RING_ENTRIES: usize = 8;
/// Кадров (стереопар) в одном DMA-буфере.
///
/// Буфер небольшой (около 5 мс), чтобы поток успевал пополняться из
/// игрового цикла, который вызывает драйвер примерно раз в 28 мс.
const BUFFER_FRAMES: usize = 256;
const BUFFER_BYTES: usize = BUFFER_FRAMES * 4;

/// Программная очередь PCM между приложением и DMA.
///
/// Приложение складывает сюда звук через системный вызов, а `pump_stream`
/// переносит готовые буферы в дескрипторы AC'97. Очередь сглаживает
/// неравномерность игрового цикла (около 170 мс при 48 кГц).
const STREAM_BYTES: usize = 128 * 1024;
const STREAM_ENTRIES: usize = BDL_ENTRIES;

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Descriptor {
    address: u32,
    length: u16,
    flags: u16,
}

const DESCRIPTOR_EMPTY: Descriptor = Descriptor {
    address: 0,
    length: 0,
    flags: 0,
};

static mut DESCRIPTORS: [Descriptor; BDL_ENTRIES] =
    [DESCRIPTOR_EMPTY; BDL_ENTRIES];
static mut PCM: [u8; STREAM_ENTRIES * BUFFER_BYTES] =
    [0; STREAM_ENTRIES * BUFFER_BYTES];
static mut STREAM: [u8; STREAM_BYTES] = [0; STREAM_BYTES];

static STREAM_HEAD: AtomicU32 = AtomicU32::new(0);
static STREAM_TAIL: AtomicU32 = AtomicU32::new(0);
static STREAM_AVAILABLE: AtomicU32 = AtomicU32::new(0);
static STREAM_SUBMITTED: AtomicU32 = AtomicU32::new(0);
static STREAM_COMPLETED: AtomicU32 = AtomicU32::new(0);
static STREAM_LAST_CIV: AtomicU32 = AtomicU32::new(0);
static STREAM_ACTIVE: AtomicBool = AtomicBool::new(false);

static READY: AtomicBool = AtomicBool::new(false);
static MIXER_BASE: AtomicU16 = AtomicU16::new(0);
static BUS_BASE: AtomicU16 = AtomicU16::new(0);
static DEVICE_ID: AtomicU16 = AtomicU16::new(0);
static ACTUAL_RATE: AtomicU32 = AtomicU32::new(SAMPLE_RATE);
static VOLUME: AtomicU32 = AtomicU32::new(100);

/// Таблица синуса: 64 отсчёта на период, амплитуда ~30000.
const SINE: [i16; 64] = [
    0, 2941, 5853, 8709, 11481, 14142, 16667, 19032, 21213, 23190, 24944,
    26458, 27716, 28708, 29424, 29856, 30000, 29856, 29424, 28708, 27716,
    26458, 24944, 23190, 21213, 19032, 16667, 14142, 11481, 8709, 5853,
    2941, 0, -2941, -5853, -8709, -11481, -14142, -16667, -19032, -21213,
    -23190, -24944, -26458, -27716, -28708, -29424, -29856, -30000, -29856,
    -29424, -28708, -27716, -26458, -24944, -23190, -21213, -19032,
    -16667, -14142, -11481, -8709, -5853, -2941,
];

fn find_device() -> Option<&'static pci::Device> {
    for index in 0..pci::count() {
        let Some(device) = pci::device(index) else {
            continue;
        };

        if device.vendor == VENDOR_INTEL
            && (device.device == DEVICE_AC97
                || device.device == DEVICE_AC97_ICH2)
        {
            return Some(device);
        }

        // Запасной вариант: любой Intel-контроллер класса audio.
        if device.vendor == VENDOR_INTEL
            && device.class == CLASS_MULTIMEDIA
            && device.subclass == SUBCLASS_AUDIO
        {
            return Some(device);
        }
    }

    None
}

fn descriptors_physical() -> u32 {
    core::ptr::addr_of!(DESCRIPTORS) as u32
}

fn pcm_physical() -> u32 {
    core::ptr::addr_of!(PCM) as u32
}

fn reset_bus() {
    let bus = BUS_BASE.load(Ordering::Relaxed);

    if bus == 0 {
        return;
    }

    // Сброс регистров bus master и ожидание снятия бита RR.
    outb(bus + PO_CR, CR_RR);

    for _ in 0..10_000 {
        if inb(bus + PO_CR) & CR_RR == 0 {
            break;
        }
    }

    outb(bus + PO_CR, 0);
    outw(bus + PO_SR, SR_ALL);
}

/// Сбрасывает программную очередь и состояние DMA-потока.
fn reset_stream_state() {
    STREAM_HEAD.store(0, Ordering::Relaxed);
    STREAM_TAIL.store(0, Ordering::Relaxed);
    STREAM_AVAILABLE.store(0, Ordering::Relaxed);
    STREAM_SUBMITTED.store(0, Ordering::Relaxed);
    STREAM_COMPLETED.store(0, Ordering::Relaxed);
    STREAM_LAST_CIV.store(0, Ordering::Relaxed);
    STREAM_ACTIVE.store(false, Ordering::Relaxed);
}

/// Переносит один буфер из программной очереди в DMA-дескриптор.
fn stream_copy_in(entry: usize, tail: usize) {
    let offset = entry * BUFFER_BYTES;
    let first = (STREAM_BYTES - tail).min(BUFFER_BYTES);
    let pcm = core::ptr::addr_of_mut!(PCM) as *mut u8;
    let stream = core::ptr::addr_of!(STREAM) as *const u8;

    unsafe {
        core::ptr::copy_nonoverlapping(stream.add(tail), pcm.add(offset), first);

        if first < BUFFER_BYTES {
            core::ptr::copy_nonoverlapping(
                stream,
                pcm.add(offset + first),
                BUFFER_BYTES - first,
            );
        }

        let descriptor =
            core::ptr::addr_of_mut!(DESCRIPTORS) as *mut Descriptor;
        let item = &mut *descriptor.add(entry);

        item.address = pcm_physical() + offset as u32;
        item.length = BUFFER_BYTES as u16;
        item.flags = 0;
    }
}

/// Заполняет освободившиеся DMA-буферы и при необходимости запускает
/// воспроизведение. Вызывается из системного вызова, без прерываний.
fn pump_stream() {
    let bus = BUS_BASE.load(Ordering::Relaxed);

    if bus == 0 {
        return;
    }

    let mut submitted = STREAM_SUBMITTED.load(Ordering::Relaxed);
    let mut completed = STREAM_COMPLETED.load(Ordering::Relaxed);
    let mut last_civ = STREAM_LAST_CIV.load(Ordering::Relaxed);
    let mut active = STREAM_ACTIVE.load(Ordering::Relaxed);

    if active {
        let status = inw(bus + PO_SR);

        // Контроллер доиграл последний разрешённый буфер и остановился
        // (например, приложение перестало присылать звук). Начинаем
        // новую серию с нулевого дескриптора.
        if status & (SR_LVBI | SR_DCH) != 0 {
            reset_bus();
            submitted = 0;
            completed = 0;
            last_civ = 0;
            active = false;
        } else {
            let civ = inb(bus + PO_CIV) as u32;

            if civ != last_civ {
                let delta = (civ + BDL_ENTRIES as u32 - last_civ)
                    % BDL_ENTRIES as u32;

                completed = (completed + delta).min(submitted);
                last_civ = civ;
            }
        }
    }

    if !active && submitted == 0 {
        reset_bus();
    }

    let mut filled = false;

    loop {
        if submitted - completed >= STREAM_ENTRIES as u32 {
            break;
        }

        let available = STREAM_AVAILABLE.load(Ordering::Relaxed);

        if available < BUFFER_BYTES as u32 {
            break;
        }

        let entry = submitted as usize % BDL_ENTRIES;
        let tail = STREAM_TAIL.load(Ordering::Relaxed) as usize;

        stream_copy_in(entry, tail);
        STREAM_TAIL.store(
            ((tail + BUFFER_BYTES) % STREAM_BYTES) as u32,
            Ordering::Relaxed,
        );
        STREAM_AVAILABLE.store(available - BUFFER_BYTES as u32, Ordering::Relaxed);
        submitted += 1;
        filled = true;
    }

    if filled {
        core::sync::atomic::fence(Ordering::SeqCst);

        if !active {
            outl(bus + PO_BDBAR, descriptors_physical());
            outb(
                bus + PO_LVI,
                ((submitted - 1) % BDL_ENTRIES as u32) as u8,
            );
            outb(bus + PO_CR, CR_RPBM);
            active = true;
            last_civ = inb(bus + PO_CIV) as u32;
        } else {
            outb(
                bus + PO_LVI,
                ((submitted - 1) % BDL_ENTRIES as u32) as u8,
            );
        }
    }

    STREAM_SUBMITTED.store(submitted, Ordering::Relaxed);
    STREAM_COMPLETED.store(completed, Ordering::Relaxed);
    STREAM_LAST_CIV.store(last_civ, Ordering::Relaxed);
    STREAM_ACTIVE.store(active, Ordering::Relaxed);
}

/// Добавляет чередующийся стерео PCM в очередь, не дожидаясь его
/// проигрывания. Возвращает количество принятых байт.
pub fn stream_write(samples: &[i16]) -> usize {
    if !ready() || samples.is_empty() {
        return 0;
    }

    let mut bytes = samples.len().saturating_mul(2) & !3;
    let available = STREAM_AVAILABLE.load(Ordering::Relaxed) as usize;
    let space = STREAM_BYTES.saturating_sub(available);

    if bytes > space {
        bytes = space & !3;
    }

    if bytes == 0 {
        // Очередь переполнена: всё равно продвигаем DMA, чтобы старые
        // данные не задерживались.
        pump_stream();
        return 0;
    }

    let head = STREAM_HEAD.load(Ordering::Relaxed) as usize;
    let first = (STREAM_BYTES - head).min(bytes);
    let source = samples.as_ptr() as *const u8;
    let stream = core::ptr::addr_of_mut!(STREAM) as *mut u8;

    unsafe {
        core::ptr::copy_nonoverlapping(source, stream.add(head), first);

        if first < bytes {
            core::ptr::copy_nonoverlapping(
                source.add(first),
                stream,
                bytes - first,
            );
        }
    }

    STREAM_HEAD.store(((head + bytes) % STREAM_BYTES) as u32, Ordering::Relaxed);
    STREAM_AVAILABLE.store((available + bytes) as u32, Ordering::Relaxed);
    pump_stream();

    bytes
}

/// Останавливает поток и очищает очередь.
pub fn stream_stop() {
    reset_bus();
    reset_stream_state();
}

/// Инициализирует первый найденный AC'97. Повторный вызов безопасен.
pub fn init() -> bool {
    if READY.load(Ordering::Relaxed) {
        return true;
    }

    let Some(device) = find_device() else {
        return false;
    };

    // I/O space (бит 0) и bus mastering (бит 2).
    let command = pci::read_u16(device.bus, device.slot, device.func, 0x04);
    pci::write_u16(
        device.bus,
        device.slot,
        device.func,
        0x04,
        command | 0x0005,
    );

    // Оба BAR должны быть диапазонами портов ввода-вывода.
    if device.bar[0] & 1 == 0 || device.bar[1] & 1 == 0 {
        return false;
    }

    let mixer = (device.bar[0] & !0x3) as u16;
    let bus = (device.bar[1] & !0x3) as u16;

    if mixer == 0 || bus == 0 {
        return false;
    }

    MIXER_BASE.store(mixer, Ordering::Relaxed);
    BUS_BASE.store(bus, Ordering::Relaxed);
    DEVICE_ID.store(device.device, Ordering::Relaxed);

    reset_bus();

    // Максимальная громкость: 0 дБ, без mute.
    outw(mixer + NAM_MASTER_VOLUME, 0x0000);
    outw(mixer + NAM_PCM_OUT_VOLUME, 0x0000);

    // Частота фронтального DAC. Если кодек не поддерживает
    // переменную частоту, он вернёт своё значение — запомним его.
    outw(mixer + NAM_PCM_DAC_RATE, SAMPLE_RATE as u16);
    let rate = inw(mixer + NAM_PCM_DAC_RATE) as u32;

    ACTUAL_RATE.store(
        if rate == 0 { SAMPLE_RATE } else { rate },
        Ordering::Relaxed,
    );
    VOLUME.store(100, Ordering::Relaxed);
    READY.store(true, Ordering::Relaxed);

    true
}

/// Есть ли готовый к работе контроллер.
pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

/// Частота, которую подтвердил кодек (обычно 48000).
pub fn sample_rate() -> u32 {
    ACTUAL_RATE.load(Ordering::Relaxed)
}

/// Идентификатор PCI-устройства (например, 0x2415).
pub fn device_id() -> u16 {
    DEVICE_ID.load(Ordering::Relaxed)
}

/// Базовый порт микшера.
pub fn mixer_base() -> u16 {
    MIXER_BASE.load(Ordering::Relaxed)
}

/// Базовый порт bus master.
pub fn bus_base() -> u16 {
    BUS_BASE.load(Ordering::Relaxed)
}

/// Текущая громкость в процентах.
pub fn volume() -> u8 {
    VOLUME.load(Ordering::Relaxed) as u8
}

/// Устанавливает громкость 0..100. Ноль включает mute.
pub fn set_volume(percent: u8) {
    let percent = percent.min(100);
    let mixer = MIXER_BASE.load(Ordering::Relaxed);

    if !ready() || mixer == 0 {
        return;
    }

    let value = if percent == 0 {
        // Бит 7 — mute левого канала, бит 15 — правого.
        0x8080
    } else {
        // Затухание в шагах по 1.5 дБ: 0 — максимум, 31 — тише всего.
        let attenuation = ((100 - percent as u32) * 31 / 100) as u16;
        attenuation | (attenuation << 8)
    };

    outw(mixer + NAM_MASTER_VOLUME, value);
    outw(mixer + NAM_PCM_OUT_VOLUME, value);
    VOLUME.store(percent as u32, Ordering::Relaxed);
}

/// Останавливает воспроизведение и сбрасывает кольцо.
pub fn stop() {
    reset_bus();
    reset_stream_state();
}

fn fill_entry<F>(
    entry: usize,
    frame_start: usize,
    frames: usize,
    sample: &F,
) -> usize
where
    F: Fn(usize) -> i16,
{
    let count = (frames - frame_start).min(BUFFER_FRAMES);
    let offset = entry * BUFFER_BYTES;

    let pcm = core::ptr::addr_of_mut!(PCM) as *mut u8;

    for frame in 0..count {
        for channel in 0..2 {
            let value = sample((frame_start + frame) * 2 + channel);
            let bytes = value.to_le_bytes();
            let at = offset + frame * 4 + channel * 2;

            unsafe {
                pcm.add(at).write(bytes[0]);
                pcm.add(at + 1).write(bytes[1]);
            }
        }
    }

    let descriptor =
        core::ptr::addr_of_mut!(DESCRIPTORS) as *mut Descriptor;

    unsafe {
        let item = &mut *descriptor.add(entry);
        item.address = pcm_physical() + offset as u32;
        item.length = (count * 4) as u16;
        item.flags = 0;
    }

    count
}

fn play_source<F>(frames: usize, sample: F) -> bool
where
    F: Fn(usize) -> i16,
{
    if !ready() || frames == 0 {
        return false;
    }

    let bus = BUS_BASE.load(Ordering::Relaxed);

    if bus == 0 {
        return false;
    }

    // Блокирующее воспроизведение не должно смешиваться с потоком.
    reset_stream_state();
    reset_bus();
    outl(bus + PO_BDBAR, descriptors_physical());

    let mut submitted = 0usize;
    let mut next_frame = 0usize;

    while submitted < RING_ENTRIES && next_frame < frames {
        let entry = submitted % BDL_ENTRIES;
        let used = fill_entry(entry, next_frame, frames, &sample);
        next_frame += used;
        submitted += 1;
    }

    if submitted == 0 {
        return false;
    }

    core::sync::atomic::fence(Ordering::SeqCst);

    let last = submitted - 1;
    outb(bus + PO_LVI, last as u8);
    outb(bus + PO_CR, CR_RPBM);

    let mut last_civ = inb(bus + PO_CIV) as usize;
    let mut completed = 0usize;
    let play_millis = (frames as u64 * 1000 / sample_rate() as u64) as u32;
    let timeout = timer::deadline_millis(play_millis.saturating_add(5_000));
    let mut spins = 0u32;

    loop {
        spins = spins.wrapping_add(1);

        if spins & 0x3FFF == 0 && timer::expired(timeout) {
            outb(bus + PO_CR, 0);
            outw(bus + PO_SR, SR_ALL);
            return false;
        }

        let civ = inb(bus + PO_CIV) as usize;

        if civ != last_civ {
            let delta = (civ + BDL_ENTRIES - last_civ) % BDL_ENTRIES;
            completed += delta;
            last_civ = civ;
        }

        while completed + RING_ENTRIES > submitted && next_frame < frames {
            let entry = submitted % BDL_ENTRIES;
            let used = fill_entry(entry, next_frame, frames, &sample);
            next_frame += used;
            submitted += 1;

            core::sync::atomic::fence(Ordering::SeqCst);
            outb(bus + PO_LVI, ((submitted - 1) % BDL_ENTRIES) as u8);
        }

        // Последний буфер завершается без сдвига CIV: ждём, пока в
        // текущем буфере не останется ни одного отсчёта.
        if next_frame >= frames
            && inb(bus + PO_CIV) as usize == (submitted - 1) % BDL_ENTRIES
            && inw(bus + PO_PICB) == 0
        {
            break;
        }

        core::hint::spin_loop();
    }

    outb(bus + PO_CR, 0);
    outw(bus + PO_SR, SR_ALL);

    true
}

/// Проигрывает чередующийся стерео PCM (L, R, L, R, ...).
///
/// Функция блокирующая: возвращается после того, как последний буфер
/// доигран. Чётное число отсчётов обязательно.
pub fn play_stereo(samples: &[i16]) -> bool {
    if samples.len() % 2 != 0 {
        return false;
    }

    play_source(samples.len() / 2, |index| samples[index])
}

/// Проигрывает моно PCM, дублируя каждый отсчёт в оба канала.
pub fn play_mono(samples: &[i16]) -> bool {
    play_source(samples.len(), |index| samples[index / 2])
}

/// Проигрывает синусоидальный тон указанной длительности.
pub fn play_tone(frequency: u32, milliseconds: u32) -> bool {
    if frequency == 0 || milliseconds == 0 {
        return false;
    }

    let rate = sample_rate();
    let frames = (rate as u64 * milliseconds as u64 / 1000) as usize;

    if frames == 0 {
        return false;
    }

    // Плавные подъём и спад по 10 мс, чтобы не было щелчков.
    let fade = (rate / 100).max(1) as usize;

    play_source(frames, |index| {
        let frame = index / 2;
        let position = (frame as u64 * frequency as u64 * 64 / rate as u64) % 64;
        let mut value = SINE[position as usize] as i64;
        let edge = frame.min(frames - 1 - frame);

        if edge < fade {
            value = value * edge as i64 / fade as i64;
        }

        value as i16
    })
}
