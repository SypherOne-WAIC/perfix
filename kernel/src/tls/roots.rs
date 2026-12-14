// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Корневые сертификаты для проверки цепочек TLS.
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
        push(out, &mut length, b"-----BEGIN CERTIFICATE-----\n")?;

        let der = self.der();
        let mut offset = 0usize;
        let mut encoded = [0u8; 64];

        // 48 байт DER дают ровно 64 символа base64 — одну строку PEM.
        while offset < der.len() {
            let count = (der.len() - offset).min(48);
            let encoded_len = encode_base64(&der[offset..offset + count], &mut encoded)?;
            push(out, &mut length, &encoded[..encoded_len])?;
            push(out, &mut length, b"\n")?;
            offset += count;
        }

        push(out, &mut length, b"-----END CERTIFICATE-----\n")?;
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
    Root {
        name: "AC RAIZ FNMT-RCM SERVIDORES SEGUROS",
        offset: 0,
        length: 626,
    },
    Root {
        name: "ACCVRAIZ1",
        offset: 626,
        length: 2007,
    },
    Root {
        name: "ANF Secure Server Root CA",
        offset: 2633,
        length: 1523,
    },
    Root {
        name: "Actalis Authentication Root CA",
        offset: 4156,
        length: 1471,
    },
    Root {
        name: "Amazon Root CA 1",
        offset: 5627,
        length: 837,
    },
    Root {
        name: "Amazon Root CA 2",
        offset: 6464,
        length: 1349,
    },
    Root {
        name: "Amazon Root CA 3",
        offset: 7813,
        length: 442,
    },
    Root {
        name: "Amazon Root CA 4",
        offset: 8255,
        length: 502,
    },
    Root {
        name: "Atos TrustedRoot Root CA ECC TLS 2021",
        offset: 8757,
        length: 537,
    },
    Root {
        name: "Atos TrustedRoot Root CA RSA TLS 2021",
        offset: 9294,
        length: 1384,
    },
    Root {
        name: "Autoridad de Certificacion Firmaprofesional CIF A62634068",
        offset: 10678,
        length: 1560,
    },
    Root {
        name: "BJCA Global Root CA1",
        offset: 12238,
        length: 1400,
    },
    Root {
        name: "BJCA Global Root CA2",
        offset: 13638,
        length: 553,
    },
    Root {
        name: "Buypass Class 2 Root CA",
        offset: 14191,
        length: 1373,
    },
    Root {
        name: "Buypass Class 3 Root CA",
        offset: 15564,
        length: 1373,
    },
    Root {
        name: "CA Disig Root R2",
        offset: 16937,
        length: 1389,
    },
    Root {
        name: "CFCA EV ROOT",
        offset: 18326,
        length: 1425,
    },
    Root {
        name: "COMODO ECC Certification Authority",
        offset: 19751,
        length: 653,
    },
    Root {
        name: "COMODO RSA Certification Authority",
        offset: 20404,
        length: 1500,
    },
    Root {
        name: "Certainly Root E1",
        offset: 21904,
        length: 507,
    },
    Root {
        name: "Certainly Root R1",
        offset: 22411,
        length: 1355,
    },
    Root {
        name: "Certigna Root CA",
        offset: 23766,
        length: 1631,
    },
    Root {
        name: "Certum EC-384 CA",
        offset: 25397,
        length: 617,
    },
    Root {
        name: "Certum Trusted Network CA",
        offset: 26014,
        length: 959,
    },
    Root {
        name: "Certum Trusted Network CA 2",
        offset: 26973,
        length: 1494,
    },
    Root {
        name: "Certum Trusted Root CA",
        offset: 28467,
        length: 1476,
    },
    Root {
        name: "D-TRUST BR Root CA 1 2020",
        offset: 29943,
        length: 735,
    },
    Root {
        name: "D-TRUST BR Root CA 2 2023",
        offset: 30678,
        length: 1453,
    },
    Root {
        name: "D-TRUST EV Root CA 1 2020",
        offset: 32131,
        length: 735,
    },
    Root {
        name: "D-TRUST EV Root CA 2 2023",
        offset: 32866,
        length: 1453,
    },
    Root {
        name: "D-TRUST Root Class 3 CA 2 2009",
        offset: 34319,
        length: 1079,
    },
    Root {
        name: "D-TRUST Root Class 3 CA 2 EV 2009",
        offset: 35398,
        length: 1095,
    },
    Root {
        name: "DigiCert Assured ID Root G2",
        offset: 36493,
        length: 922,
    },
    Root {
        name: "DigiCert Assured ID Root G3",
        offset: 37415,
        length: 586,
    },
    Root {
        name: "DigiCert Global Root G2",
        offset: 38001,
        length: 914,
    },
    Root {
        name: "DigiCert Global Root G3",
        offset: 38915,
        length: 579,
    },
    Root {
        name: "DigiCert TLS ECC P384 Root G5",
        offset: 39494,
        length: 541,
    },
    Root {
        name: "DigiCert TLS RSA4096 Root G5",
        offset: 40035,
        length: 1386,
    },
    Root {
        name: "DigiCert Trusted Root G4",
        offset: 41421,
        length: 1428,
    },
    Root {
        name: "GDCA TrustAUTH R5 ROOT",
        offset: 42849,
        length: 1420,
    },
    Root {
        name: "GTS Root R1",
        offset: 44269,
        length: 1371,
    },
    Root {
        name: "GTS Root R3",
        offset: 45640,
        length: 525,
    },
    Root {
        name: "GTS Root R4",
        offset: 46165,
        length: 525,
    },
    Root {
        name: "GlobalSign",
        offset: 46690,
        length: 480,
    },
    Root {
        name: "GlobalSign",
        offset: 47170,
        length: 546,
    },
    Root {
        name: "GlobalSign",
        offset: 47716,
        length: 867,
    },
    Root {
        name: "GlobalSign",
        offset: 48583,
        length: 1415,
    },
    Root {
        name: "GlobalSign Root E46",
        offset: 49998,
        length: 527,
    },
    Root {
        name: "GlobalSign Root R46",
        offset: 50525,
        length: 1374,
    },
    Root {
        name: "Go Daddy Root Certificate Authority - G2",
        offset: 51899,
        length: 969,
    },
    Root {
        name: "HARICA TLS ECC Root CA 2021",
        offset: 52868,
        length: 600,
    },
    Root {
        name: "HARICA TLS RSA Root CA 2021",
        offset: 53468,
        length: 1448,
    },
    Root {
        name: "Hellenic Academic and Research Institutions ECC RootCA 2015",
        offset: 54916,
        length: 711,
    },
    Root {
        name: "Hellenic Academic and Research Institutions RootCA 2015",
        offset: 55627,
        length: 1551,
    },
    Root {
        name: "HiPKI Root CA - G1",
        offset: 57178,
        length: 1390,
    },
    Root {
        name: "Hongkong Post Root CA 3",
        offset: 58568,
        length: 1491,
    },
    Root {
        name: "ISRG Root X1",
        offset: 60059,
        length: 1391,
    },
    Root {
        name: "ISRG Root X2",
        offset: 61450,
        length: 543,
    },
    Root {
        name: "IdenTrust Commercial Root CA 1",
        offset: 61993,
        length: 1380,
    },
    Root {
        name: "IdenTrust Public Sector Root CA 1",
        offset: 63373,
        length: 1386,
    },
    Root {
        name: "Izenpe.com",
        offset: 64759,
        length: 1525,
    },
    Root {
        name: "Microsec e-Szigno Root CA 2009",
        offset: 66284,
        length: 1038,
    },
    Root {
        name: "Microsoft ECC Root Certificate Authority 2017",
        offset: 67322,
        length: 605,
    },
    Root {
        name: "Microsoft RSA Root Certificate Authority 2017",
        offset: 67927,
        length: 1452,
    },
    Root {
        name: "NAVER Global Root Certification Authority",
        offset: 69379,
        length: 1446,
    },
    Root {
        name: "NetLock Arany (Class Gold) Ftanstvny",
        offset: 70825,
        length: 1049,
    },
    Root {
        name: "OISTE Server Root ECC G1",
        offset: 71874,
        length: 569,
    },
    Root {
        name: "OISTE Server Root RSA G1",
        offset: 72443,
        length: 1415,
    },
    Root {
        name: "OISTE WISeKey Global Root GB CA",
        offset: 73858,
        length: 953,
    },
    Root {
        name: "OISTE WISeKey Global Root GC CA",
        offset: 74811,
        length: 621,
    },
    Root {
        name: "OU=AC RAIZ FNMT-RCM,O=FNMT-RCM,C=ES",
        offset: 75432,
        length: 1415,
    },
    Root {
        name: "OU=Security Communication RootCA2,O=SECOM Trust Systems CO.,LTD.,C=JP",
        offset: 76847,
        length: 891,
    },
    Root {
        name: "OU=certSIGN ROOT CA G2,O=CERTSIGN SA,C=RO",
        offset: 77738,
        length: 1355,
    },
    Root {
        name: "QuoVadis Root CA 1 G3",
        offset: 79093,
        length: 1380,
    },
    Root {
        name: "QuoVadis Root CA 2 G3",
        offset: 80473,
        length: 1380,
    },
    Root {
        name: "QuoVadis Root CA 3 G3",
        offset: 81853,
        length: 1380,
    },
    Root {
        name: "SECOM TLS ECC Root CA 2024",
        offset: 83233,
        length: 592,
    },
    Root {
        name: "SECOM TLS RSA Root CA 2024",
        offset: 83825,
        length: 1438,
    },
    Root {
        name: "SSL.com EV Root Certification Authority ECC",
        offset: 85263,
        length: 664,
    },
    Root {
        name: "SSL.com EV Root Certification Authority RSA R2",
        offset: 85927,
        length: 1519,
    },
    Root {
        name: "SSL.com Root Certification Authority ECC",
        offset: 87446,
        length: 657,
    },
    Root {
        name: "SSL.com Root Certification Authority RSA",
        offset: 88103,
        length: 1505,
    },
    Root {
        name: "SSL.com TLS ECC Root CA 2022",
        offset: 89608,
        length: 574,
    },
    Root {
        name: "SSL.com TLS RSA Root CA 2022",
        offset: 90182,
        length: 1421,
    },
    Root {
        name: "SZAFIR ROOT CA2",
        offset: 91603,
        length: 886,
    },
    Root {
        name: "Sectigo Public Server Authentication Root E46",
        offset: 92489,
        length: 574,
    },
    Root {
        name: "Sectigo Public Server Authentication Root R46",
        offset: 93063,
        length: 1422,
    },
    Root {
        name: "SecureSign Root CA14",
        offset: 94485,
        length: 1398,
    },
    Root {
        name: "SecureSign Root CA15",
        offset: 95883,
        length: 551,
    },
    Root {
        name: "Security Communication ECC RootCA1",
        offset: 96434,
        length: 572,
    },
    Root {
        name: "Starfield Root Certificate Authority - G2",
        offset: 97006,
        length: 993,
    },
    Root {
        name: "Starfield Services Root Certificate Authority - G2",
        offset: 97999,
        length: 1011,
    },
    Root {
        name: "SwissSign RSA TLS Root CA 2022 - 1",
        offset: 99010,
        length: 1431,
    },
    Root {
        name: "T-TeleSec GlobalRoot Class 2",
        offset: 100441,
        length: 967,
    },
    Root {
        name: "T-TeleSec GlobalRoot Class 3",
        offset: 101408,
        length: 967,
    },
    Root {
        name: "TUBITAK Kamu SM SSL Kok Sertifikasi - Surum 1",
        offset: 102375,
        length: 1127,
    },
    Root {
        name: "TWCA CYBER Root CA",
        offset: 103502,
        length: 1425,
    },
    Root {
        name: "TWCA Global Root CA",
        offset: 104927,
        length: 1349,
    },
    Root {
        name: "TWCA Root Certification Authority",
        offset: 106276,
        length: 895,
    },
    Root {
        name: "Telekom Security TLS ECC Root 2020",
        offset: 107171,
        length: 582,
    },
    Root {
        name: "Telekom Security TLS RSA Root 2023",
        offset: 107753,
        length: 1463,
    },
    Root {
        name: "Telia EC TLS Root CA v3",
        offset: 109216,
        length: 566,
    },
    Root {
        name: "Telia RSA TLS Root CA v3",
        offset: 109782,
        length: 1414,
    },
    Root {
        name: "Telia Root CA v2",
        offset: 111196,
        length: 1400,
    },
    Root {
        name: "TrustAsia Global Root CA G3",
        offset: 112596,
        length: 1449,
    },
    Root {
        name: "TrustAsia Global Root CA G4",
        offset: 114045,
        length: 601,
    },
    Root {
        name: "TrustAsia TLS ECC Root CA",
        offset: 114646,
        length: 565,
    },
    Root {
        name: "TrustAsia TLS RSA Root CA",
        offset: 115211,
        length: 1412,
    },
    Root {
        name: "TunTrust Root CA",
        offset: 116623,
        length: 1463,
    },
    Root {
        name: "UCA Extended Validation Root",
        offset: 118086,
        length: 1374,
    },
    Root {
        name: "UCA Global G2 Root",
        offset: 119460,
        length: 1354,
    },
    Root {
        name: "USERTrust ECC Certification Authority",
        offset: 120814,
        length: 659,
    },
    Root {
        name: "USERTrust RSA Certification Authority",
        offset: 121473,
        length: 1506,
    },
    Root {
        name: "e-Szigno Root CA 2017",
        offset: 122979,
        length: 580,
    },
    Root {
        name: "emSign Root CA - G1",
        offset: 123559,
        length: 920,
    },
    Root {
        name: "vTrus ECC Root CA",
        offset: 124479,
        length: 531,
    },
    Root {
        name: "vTrus Root CA",
        offset: 125010,
        length: 1370,
    },
];
