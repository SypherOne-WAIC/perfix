#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

"""Собирает kernel/src/tls/roots.rs из системного набора корневых CA.

Оставляются сертификаты с ключами RSA (2048/3072/4096 бит) и ECDSA
(prime256v1, secp384r1): TLS-клиент Perfix проверяет подписи RSA и ECDSA. Каждый корень встраивается
как DER, чтобы не разбирать PEM в ядре.

Использование: python3 tools/gen-roots.py [--bundle путь] [--out путь]
"""

import argparse
import base64
import re
import subprocess
import sys

DEFAULT_BUNDLE = "/etc/ssl/certs/ca-certificates.crt"
DEFAULT_OUT = "kernel/src/tls/roots.rs"

RSA_OID = bytes.fromhex("2a864886f70d010101")


def pem_to_der(pem: bytes) -> bytes:
    return base64.b64decode(b"".join(line for line in pem.splitlines() if not line.startswith(b"---")))


def der_tlv(data: bytes, pos: int):
    """Читает один DER-элемент: (tag, начало значения, конец значения, конец элемента)."""
    tag = data[pos]
    first = data[pos + 1]
    pos += 2

    if first & 0x80:
        count = first & 0x7F
        length = int.from_bytes(data[pos:pos + count], "big")
        pos += count
    else:
        length = first

    return tag, pos, pos + length, pos + length


def spki_info(cert: bytes):
    """Возвращает (алгоритм, размер ключа RSA) или None."""
    # Certificate ::= SEQUENCE { tbs, sigalg, sig }
    _, tbs_start, tbs_end, _ = der_tlv(cert, 0)
    # tbsCertificate ::= SEQUENCE { ... }
    _, pos, tbs_body_end, _ = der_tlv(cert, tbs_start)

    if cert[pos] == 0xA0:  # version [0]
        _, _, _, pos = der_tlv(cert, pos)

    for _ in range(4):  # serial, signature, issuer, validity
        _, _, _, pos = der_tlv(cert, pos)

    # subject
    _, _, _, pos = der_tlv(cert, pos)

    # subjectPublicKeyInfo
    tag, spki_start, spki_end, _ = der_tlv(cert, pos)
    assert tag == 0x30

    # algorithm
    _, alg_start, alg_end, _ = der_tlv(cert, spki_start)
    # OID
    _, oid_start, oid_end, oid_element_end = der_tlv(cert, alg_start)
    oid = cert[oid_start:oid_end]

    if oid != RSA_OID:
        if oid == bytes.fromhex("2a8648ce3d0201"):
            # id-ecPublicKey: параметр — OID кривой.
            tag, param_start, param_end, _ = der_tlv(cert, oid_element_end)

            if tag == 0x06 and cert[param_start:param_end] == bytes.fromhex("2a8648ce3d030107"):
                return ("ec", 256)

            if tag == 0x06 and cert[param_start:param_end] == bytes.fromhex("2b81040022"):
                return ("ec", 384)

            return ("other", 0)

        return ("other", 0)

    # BIT STRING -> RSAPublicKey ::= SEQUENCE { modulus, exponent }
    _, bits_start, bits_end, _ = der_tlv(cert, alg_end)
    key = cert[bits_start + 1:bits_end]
    _, key_start, key_end, _ = der_tlv(key, 0)
    _, mod_start, mod_end, _ = der_tlv(key, key_start)
    modulus = key[mod_start:mod_end].lstrip(b"\x00")
    return ("rsa", len(modulus) * 8)


def subject(cert: bytes) -> str:
    try:
        out = subprocess.run(
            ["openssl", "x509", "-inform", "DER", "-noout", "-subject", "-nameopt", "RFC2253"],
            input=cert, capture_output=True, check=True,
        )
        text = out.stdout.decode(errors="replace").strip()
        match = re.search(r"CN=([^,]+)", text)
        return match.group(1) if match else text.removeprefix("subject=")
    except Exception:
        return "unknown"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bundle", default=DEFAULT_BUNDLE)
    parser.add_argument("--out", default=DEFAULT_OUT)
    args = parser.parse_args()

    binary_path = args.out.replace(".rs", ".bin")

    try:
        bundle = open(args.bundle, "rb").read()
    except OSError as error:
        print(f"cannot read {args.bundle}: {error}", file=sys.stderr)
        return 1

    blocks = re.findall(rb"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----", bundle, re.S)
    roots = []
    seen = {}

    # Сохраняем корни из предыдущей таблицы: системный набор CA может
    # отличаться между машинами, и терять уже доверенные сертификаты нельзя.
    try:
        old_binary = open(binary_path, "rb").read()
        old_table = open(args.out, encoding="utf-8").read()
        for match in re.finditer(
            r'name: "([^"]*)",\s*offset: (\d+),\s*length: (\d+)', old_table
        ):
            name, offset, length = match.group(1), int(match.group(2)), int(match.group(3))
            der = old_binary[offset:offset + length]
            if der and der not in seen:
                seen[der] = len(roots)
                roots.append((name, der))
    except OSError:
        pass

    for block in blocks:
        der = pem_to_der(block)
        kind, bits = spki_info(der)

        if not (kind == "ec" or (kind == "rsa" and bits >= 2048)):
            continue

        if der in seen:
            continue

        name = subject(der)
        name = re.sub(r"\\[0-9A-Fa-f]{2}", "", name)
        name = "".join(ch if 32 <= ord(ch) < 127 else "?" for ch in name)
        name = name.replace("\\", "").replace('"', "'")
        seen[der] = len(roots)
        roots.append((name, der))

    roots.sort()

    blob = bytearray()
    entries = []

    for name, der in roots:
        entries.append((name, len(blob), len(der)))
        blob += der

    with open(binary_path, "wb") as binary:
        binary.write(blob)

    with open(args.out, "w", encoding="utf-8") as out:
        out.write(
            """//! Корневые сертификаты для проверки цепочек TLS.
//!
//! Файл сгенерирован tools/gen-roots.py из системного набора CA
//! (ca-certificates): корни с ключами RSA 2048+ бит и ECDSA P-256/P-384.
//! DER-сертификаты лежат подряд в roots.bin, таблица — здесь.
//! Не редактируйте вручную — перезапустите генератор.

static ROOTS_BIN: &[u8] = include_bytes!("roots.bin");

/// Доверенный корневой сертификат.
pub struct Root {
    #[allow(dead_code)]
    pub name: &'static str,
    offset: usize,
    length: usize,
}

impl Root {
    /// DER-кодировка сертификата.
    pub fn der(&self) -> &'static [u8] {
        &ROOTS_BIN[self.offset..self.offset + self.length]
    }

    /// Длина PEM-представления этого сертификата.
    fn pem_len(&self) -> usize {
        pem_length(self.length)
    }

    /// Записывает сертификат в PEM без завершающего NUL.
    fn write_pem(&self, out: &mut [u8]) -> Option<usize> {
        let mut length = 0usize;
        push(out, &mut length, b"-----BEGIN CERTIFICATE-----\\n")?;

        let der = self.der();
        let mut offset = 0usize;
        let mut encoded = [0u8; 64];

        // 48 байт DER дают ровно 64 символа base64 — одну строку PEM.
        while offset < der.len() {
            let count = (der.len() - offset).min(48);
            let encoded_len = encode_base64(&der[offset..offset + count], &mut encoded)?;
            push(out, &mut length, &encoded[..encoded_len])?;
            push(out, &mut length, b"\\n")?;
            offset += count;
        }

        push(out, &mut length, b"-----END CERTIFICATE-----\\n")?;
        Some(length)
    }
}

/// Длина PEM-бандла со всеми корневыми сертификатами.
pub fn bundle_size() -> usize {
    ROOTS.iter().map(Root::pem_len).sum()
}

/// Записывает все корневые сертификаты в PEM-бандл (формат
/// `/etc/ssl/certs/ca-certificates.crt`).
pub fn write_bundle(out: &mut [u8]) -> Option<usize> {
    let mut length = 0usize;

    for root in ROOTS {
        let written = root.write_pem(&mut out[length..])?;
        length += written;
    }

    Some(length)
}

fn pem_length(der_len: usize) -> usize {
    let base64_len = (der_len + 2) / 3 * 4;
    28 + base64_len + (base64_len + 63) / 64 + 26
}

fn push(out: &mut [u8], length: &mut usize, data: &[u8]) -> Option<()> {
    if *length + data.len() > out.len() {
        return None;
    }

    out[*length..*length + data.len()].copy_from_slice(data);
    *length += data.len();
    Some(())
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(input: &[u8], out: &mut [u8]) -> Option<usize> {
    if input.is_empty() || input.len() > 48 || out.len() < 64 {
        return None;
    }

    let mut length = 0usize;
    let mut index = 0usize;

    while index + 3 <= input.len() {
        let value = ((input[index] as u32) << 16)
            | ((input[index + 1] as u32) << 8)
            | input[index + 2] as u32;
        out[length] = BASE64[((value >> 18) & 0x3f) as usize];
        out[length + 1] = BASE64[((value >> 12) & 0x3f) as usize];
        out[length + 2] = BASE64[((value >> 6) & 0x3f) as usize];
        out[length + 3] = BASE64[(value & 0x3f) as usize];
        length += 4;
        index += 3;
    }

    match input.len() - index {
        1 => {
            let value = (input[index] as u32) << 16;
            out[length] = BASE64[((value >> 18) & 0x3f) as usize];
            out[length + 1] = BASE64[((value >> 12) & 0x3f) as usize];
            out[length + 2] = b'=';
            out[length + 3] = b'=';
            length += 4;
        }
        2 => {
            let value = ((input[index] as u32) << 16) | ((input[index + 1] as u32) << 8);
            out[length] = BASE64[((value >> 18) & 0x3f) as usize];
            out[length + 1] = BASE64[((value >> 12) & 0x3f) as usize];
            out[length + 2] = BASE64[((value >> 6) & 0x3f) as usize];
            out[length + 3] = b'=';
            length += 4;
        }
        _ => {}
    }

    Some(length)
}

pub static ROOTS: &[Root] = &[
"""
        )

        for name, offset, length in entries:
            out.write(
                f'    Root {{\n        name: "{name}",\n'
                f"        offset: {offset},\n        length: {length},\n    }},\n"
            )

        out.write("];\n")

    print(
        f"roots: {len(entries)}, der bytes: {len(blob)}, "
        f"file: {args.out}, binary: {binary_path}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
