// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Проверка подписей ECDSA на кривой P-384 (secp384r1).
//!
//! Нужна для цепочек сертификатов, где корневой или промежуточный ключ —
//! P-384 (Sectigo Public Server Authentication Root E46, GTS Root R4).
//! Поддерживается только проверка подписи: обмен ключами TLS по-прежнему
//! использует X25519 или P-256.
//!
//! Точки считаются в якобиевых координатах, поле и порядок группы — через
//! арифметику Монтгомери из [`super::bignum`]. Проверяется тест-векторами
//! на хосте (tools/crypto-check) и реальными сертификатами в QEMU.

use super::bignum::{add, cmp, from_be_bytes, sub, to_be_bytes, Montgomery};
use super::sha384::sha384;
use core::cmp::Ordering;

type Scalar = [u64; 6];

/// p = 2^384 - 2^128 - 2^96 + 2^32 - 1.
const P: Scalar = [
    0x00000000FFFFFFFF,
    0xFFFFFFFF00000000,
    0xFFFFFFFFFFFFFFFE,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
];

/// Порядок группы n.
const N: Scalar = [
    0xECEC196ACCC52973,
    0x581A0DB248B0A77A,
    0xC7634D81F4372DDF,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
];

/// Базовая точка G.
const GX: Scalar = [
    0x3A545E3872760AB7,
    0x5502F25DBF55296C,
    0x59F741E082542A38,
    0x6E1D3B628BA79B98,
    0x8EB1C71EF320AD74,
    0xAA87CA22BE8B0537,
];

const GY: Scalar = [
    0x7A431D7C90EA0E5F,
    0x0A60B1CE1D7E819D,
    0xE9DA3113B5F0B8C0,
    0xF8F41DBD289A147C,
    0x5D9E98BF9292DC29,
    0x3617DE4A96262C6F,
];

/// Свободный коэффициент кривой b.
const B: Scalar = [
    0x2A85C8EDD3EC2AEF,
    0xC656398D8A2ED19D,
    0x0314088F5013875A,
    0x181D9C6EFE814112,
    0x988E056BE3F82D19,
    0xB3312FA7E23EE7E4,
];

/// Точка в якобиевых координатах; координаты — в форме Монтгомери.
#[derive(Clone, Copy)]
struct Point {
    x: Scalar,
    y: Scalar,
    z: Scalar,
    infinity: bool,
}

impl Point {
    const INFINITY: Self = Self {
        x: [0; 6],
        y: [0; 6],
        z: [0; 6],
        infinity: true,
    };
}

fn is_zero(value: &Scalar) -> bool {
    value.iter().all(|&limb| limb == 0)
}

/// p - 2 и n - 2: показатели для обращения в поле и в группе.
fn inverted_p() -> Scalar {
    let mut exponent = P;
    exponent[0] -= 2;
    exponent
}

fn inverted_n() -> Scalar {
    let mut exponent = N;
    exponent[0] -= 2;
    exponent
}

/// Арифметика кривой P-384.
struct Curve {
    field: Montgomery<6>,
    order: Montgomery<6>,
}

impl Curve {
    fn new() -> Option<Self> {
        Some(Self {
            field: Montgomery::new(&P)?,
            order: Montgomery::new(&N)?,
        })
    }

    fn add_field(&self, a: &Scalar, b: &Scalar) -> Scalar {
        let mut sum = [0u64; 6];
        let carry = add(a, b, &mut sum);

        if carry != 0 || cmp(&sum, &P) != Ordering::Less {
            let wide = sum;
            sub(&wide, &P, &mut sum);
        }

        sum
    }

    fn sub_field(&self, a: &Scalar, b: &Scalar) -> Scalar {
        if cmp(a, b) != Ordering::Less {
            let mut difference = [0u64; 6];
            sub(a, b, &mut difference);
            return difference;
        }

        // a - b + p
        let mut adjusted = [0u64; 6];
        sub(b, a, &mut adjusted);
        let mut difference = [0u64; 6];
        sub(&P, &adjusted, &mut difference);
        difference
    }

    /// Умножение по модулю p (аргументы и результат — в форме Монтгомери).
    fn mul_field(&self, a: &Scalar, b: &Scalar) -> Scalar {
        self.field.multiply(a, b)
    }

    fn to_field(&self, value: &Scalar) -> Scalar {
        self.field.to_montgomery(value)
    }

    fn from_field(&self, value: &Scalar) -> Scalar {
        self.field.from_montgomery(value)
    }

    fn times2(&self, value: &Scalar) -> Scalar {
        self.add_field(value, value)
    }

    fn times3(&self, value: &Scalar) -> Scalar {
        let doubled = self.times2(value);
        self.add_field(&doubled, value)
    }

    fn times4(&self, value: &Scalar) -> Scalar {
        let doubled = self.times2(value);
        self.times2(&doubled)
    }

    fn times8(&self, value: &Scalar) -> Scalar {
        let doubled = self.times4(value);
        self.times2(&doubled)
    }

    /// Удвоение точки (a = -3, формулы dbl-2001-b).
    fn double(&self, point: &Point) -> Point {
        if point.infinity || is_zero(&point.y) {
            return Point::INFINITY;
        }

        let delta = self.mul_field(&point.z, &point.z);
        let gamma = self.mul_field(&point.y, &point.y);
        let beta = self.mul_field(&point.x, &gamma);

        let left = self.sub_field(&point.x, &delta);
        let right = self.add_field(&point.x, &delta);
        let alpha = self.times3(&self.mul_field(&left, &right));

        let x = self.sub_field(&self.mul_field(&alpha, &alpha), &self.times8(&beta));

        let z = {
            let sum = self.add_field(&point.y, &point.z);
            let square = self.mul_field(&sum, &sum);
            let difference = self.sub_field(&square, &gamma);
            self.sub_field(&difference, &delta)
        };

        let y = self.sub_field(
            &self.mul_field(&alpha, &self.sub_field(&self.times4(&beta), &x)),
            &self.times8(&self.mul_field(&gamma, &gamma)),
        );

        Point {
            x,
            y,
            z,
            infinity: false,
        }
    }

    /// R = u1*G + u2*Q в якобиевых координатах.
    fn combine(&self, u1: &Scalar, u2: &Scalar, q: &Point) -> Option<Point> {
        let one = [1u64, 0, 0, 0, 0, 0];

        let g = Point {
            x: self.to_field(&GX),
            y: self.to_field(&GY),
            z: self.to_field(&one),
            infinity: false,
        };

        let first = self.normalize(&self.multiply(u1, &g))?;
        let second = self.normalize(&self.multiply(u2, q))?;
        Some(self.add_affine(&first, &second))
    }

    /// Приводит точку к z = 1 (аффинное представление в форме Монтгомери).
    fn normalize(&self, point: &Point) -> Option<Point> {
        if point.infinity || is_zero(&point.z) {
            return None;
        }

        let z = self.field.power(&self.from_field(&point.z), &inverted_p());
        let z = self.to_field(&z);
        let z_squared = self.mul_field(&z, &z);

        Some(Point {
            x: self.mul_field(&point.x, &z_squared),
            y: self.mul_field(&point.y, &self.mul_field(&z_squared, &z)),
            z: self.to_field(&[1u64, 0, 0, 0, 0, 0]),
            infinity: false,
        })
    }

    /// Прибавление аффинной точки к якобиевой (mixed addition).
    fn add_affine(&self, point: &Point, other: &Point) -> Point {
        if point.infinity {
            return *other;
        }

        if other.infinity {
            return *point;
        }

        let z_squared = self.mul_field(&point.z, &point.z);
        let u2 = self.mul_field(&other.x, &z_squared);
        let s2 = self.mul_field(&self.mul_field(&other.y, &point.z), &z_squared);

        let h = self.sub_field(&u2, &point.x);
        let r = self.sub_field(&s2, &point.y);

        if is_zero(&h) {
            if is_zero(&r) {
                return self.double(point);
            }

            return Point::INFINITY;
        }

        let h_squared = self.mul_field(&h, &h);
        let h_cubed = self.mul_field(&h_squared, &h);
        let v = self.mul_field(&point.x, &h_squared);

        let x = self.sub_field(
            &self.sub_field(&self.mul_field(&r, &r), &h_cubed),
            &self.times2(&v),
        );

        let y = self.sub_field(
            &self.mul_field(&r, &self.sub_field(&v, &x)),
            &self.mul_field(&point.y, &h_cubed),
        );

        Point {
            x,
            y,
            z: self.mul_field(&point.z, &h),
            infinity: false,
        }
    }

    /// Проверяет, лежит ли точка (в форме Монтгомери) на кривой.
    #[allow(dead_code)]
    fn on_curve(&self, x: &Scalar, y: &Scalar) -> bool {
        let three_x = self.times3(x);
        let x_squared = self.mul_field(x, x);
        let x_cubed = self.mul_field(&x_squared, x);
        let right = self.add_field(
            &self.sub_field(&x_cubed, &three_x),
            &self.to_field(&B),
        );

        self.mul_field(y, y) == right
    }

    /// Умножение точки на скаляр (двойное с прибавлением).
    fn multiply(&self, scalar: &Scalar, point: &Point) -> Point {
        let mut result = Point::INFINITY;
        let mut started = false;

        for bit in (0..384).rev() {
            let set = (scalar[bit / 64] >> (bit % 64)) & 1 != 0;

            if !started {
                if !set {
                    continue;
                }

                started = true;
                result = *point;
                continue;
            }

            result = self.double(&result);

            if set {
                result = self.add_affine(&result, point);
            }
        }

        result
    }

    fn scalar_from_bytes(bytes: &[u8; 48]) -> Scalar {
        let mut value = [0u64; 6];
        from_be_bytes(bytes, &mut value);
        value
    }

    fn scalar_from_slice(bytes: &[u8]) -> Option<Scalar> {
        if bytes.len() > 48 {
            return None;
        }

        let mut padded = [0u8; 48];
        padded[48 - bytes.len()..].copy_from_slice(bytes);
        Some(Self::scalar_from_bytes(&padded))
    }

    fn reduce_mod_order(&self, value: &Scalar) -> Scalar {
        if cmp(value, &N) == Ordering::Less {
            *value
        } else {
            let mut reduced = [0u64; 6];
            sub(value, &N, &mut reduced);
            reduced
        }
    }

    fn mul_mod_order(&self, a: &Scalar, b: &Scalar) -> Scalar {
        let left = self.order.to_montgomery(a);
        let right = self.order.to_montgomery(b);
        self.order.from_montgomery(&self.order.multiply(&left, &right))
    }

    fn invert_mod_order(&self, value: &Scalar) -> Scalar {
        self.order.power(value, &inverted_n())
    }
}

/// Читает один DER-элемент: (тег, значение).
fn der_element<'a>(data: &'a [u8], position: &mut usize) -> Option<(u8, &'a [u8])> {
    let start = *position;

    if start + 2 > data.len() {
        return None;
    }

    let tag = data[start];
    let first = data[start + 1];

    let (length, header) = if first & 0x80 != 0 {
        let count = (first & 0x7f) as usize;

        if count == 0 || count > 4 || start + 2 + count > data.len() {
            return None;
        }

        let mut length = 0usize;

        for index in 0..count {
            length = (length << 8) | data[start + 2 + index] as usize;
        }

        (length, 2 + count)
    } else {
        (first as usize, 2)
    };

    let body = start + header;

    if body + length > data.len() {
        return None;
    }

    *position = body + length;
    Some((tag, &data[body..body + length]))
}

fn strip_leading_zero(bytes: &[u8]) -> &[u8] {
    let mut start = 0usize;

    while start + 1 < bytes.len() && bytes[start] == 0 {
        start += 1;
    }

    &bytes[start..]
}

/// Разбирает DER-подпись ECDSA: SEQUENCE { r INTEGER, s INTEGER }.
fn parse_signature(der: &[u8]) -> Option<(Scalar, Scalar)> {
    let mut position = 0;
    let (tag, sequence) = der_element(der, &mut position)?;

    if tag != 0x30 {
        return None;
    }

    let mut inner = 0;
    let (r_tag, r) = der_element(sequence, &mut inner)?;
    let (s_tag, s) = der_element(sequence, &mut inner)?;

    if r_tag != 0x02 || s_tag != 0x02 {
        return None;
    }

    Some((
        Curve::scalar_from_slice(strip_leading_zero(r))?,
        Curve::scalar_from_slice(strip_leading_zero(s))?,
    ))
}

/// Проверяет подпись ECDSA P-384 по готовому SHA-384 хешу.
///
/// `public_key` — содержимое BIT STRING из SubjectPublicKeyInfo:
/// несжатая точка `0x04 || X || Y` (97 байт).
pub fn verify(public_key: &[u8], signature: &[u8], digest: &[u8; 48]) -> bool {
    let Some(curve) = Curve::new() else {
        return false;
    };

    if public_key.len() != 97 || public_key[0] != 0x04 {
        return false;
    }

    let mut x = [0u8; 48];
    let mut y = [0u8; 48];
    x.copy_from_slice(&public_key[1..49]);
    y.copy_from_slice(&public_key[49..97]);

    let Some((r, s)) = parse_signature(signature) else {
        return false;
    };

    if is_zero(&r)
        || is_zero(&s)
        || cmp(&r, &N) != Ordering::Less
        || cmp(&s, &N) != Ordering::Less
    {
        return false;
    }

    let e = curve.reduce_mod_order(&Curve::scalar_from_bytes(digest));
    let w = curve.invert_mod_order(&s);
    let u1 = curve.mul_mod_order(&e, &w);
    let u2 = curve.mul_mod_order(&r, &w);

    let public = Point {
        x: curve.to_field(&Curve::scalar_from_bytes(&x)),
        y: curve.to_field(&Curve::scalar_from_bytes(&y)),
        z: curve.to_field(&[1u64, 0, 0, 0, 0, 0]),
        infinity: false,
    };

    let Some(point) = curve.combine(&u1, &u2, &public) else {
        return false;
    };

    let Some(point) = curve.normalize(&point) else {
        return false;
    };

    let x_value = curve.from_field(&point.x);
    curve.reduce_mod_order(&x_value) == r
}

/// Проверяет подпись ECDSA P-384/SHA-384 по сообщению.
pub fn verify_sha384(public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    verify(public_key, signature, &sha384(message))
}

/// Умножает базовую точку на скаляр и возвращает открытый ключ
/// в несжатом виде: `0x04 || X || Y`. Нужно для тест-векторов.
#[allow(dead_code)]
pub fn public_key(private: &[u8; 48]) -> Option<[u8; 97]> {
    let curve = Curve::new()?;
    let scalar = curve.reduce_mod_order(&Curve::scalar_from_bytes(private));

    if is_zero(&scalar) {
        return None;
    }

    let one = [1u64, 0, 0, 0, 0, 0];
    let base = Point {
        x: curve.to_field(&GX),
        y: curve.to_field(&GY),
        z: curve.to_field(&one),
        infinity: false,
    };

    let point = curve.normalize(&curve.multiply(&scalar, &base))?;
    let x = curve.from_field(&point.x);
    let y = curve.from_field(&point.y);

    let mut out = [0u8; 97];
    out[0] = 0x04;
    to_be_bytes(&x, &mut out[1..49]);
    to_be_bytes(&y, &mut out[49..97]);
    Some(out)
}
