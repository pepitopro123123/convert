//! Port of `src/handlers/xtencode/extraUTF.ts`: UTF-1, UTF-7, UTF-8-Mod and UTF-EBCDIC.
//!
//! JavaScript strings are sequences of UTF-16 code units. Handlers can observe lone
//! surrogates (UTF-16/32 decoding, `String.fromCodePoint` in the extra codecs), so these
//! routines operate on `&[u16]` instead of Rust `String`.

use crate::errors::ConvertError;

type JsUnits = [u16];

/// Appends the UTF-16 code units of `String.fromCodePoint(cp)` (surrogates are accepted).
fn push_code_point(out: &mut Vec<u16>, cp: u32) {
    if cp <= 0xffff {
        out.push(cp as u16);
    } else {
        let value = cp - 0x10000;
        out.push((0xd800 + (value >> 10)) as u16);
        out.push((0xdc00 + (value & 0x3ff)) as u16);
    }
}

/// `String.fromCodePoint(cp)`: throws `RangeError` for values above U+10FFFF.
fn push_code_point_checked(out: &mut Vec<u16>, cp: u64) -> Result<(), ConvertError> {
    if cp > 0x10ffff {
        return Err(ConvertError::range_error(format!(
            "Invalid code point {cp}"
        )));
    }
    push_code_point(out, cp as u32);
    Ok(())
}

/// Reads one Unicode code point at `*index`, advancing by one or two UTF-16 code units.
pub(crate) fn next_code_point(units: &JsUnits, index: &mut usize) -> u32 {
    let first = units[*index];
    *index += 1;
    if (0xd800..=0xdbff).contains(&first) && *index < units.len() {
        let second = units[*index];
        if (0xdc00..=0xdfff).contains(&second) {
            *index += 1;
            return 0x10000 + (((first as u32) - 0xd800) << 10) + ((second as u32) - 0xdc00);
        }
    }
    first as u32
}

/// `String.prototype.codePointAt(0)` (or `undefined` for an empty string).
pub(crate) fn first_code_point(units: &JsUnits) -> Option<u32> {
    if units.is_empty() {
        None
    } else {
        let mut index = 0;
        Some(next_code_point(units, &mut index))
    }
}

// ---------------------------------------------------------------------------
// UTF-1
// ---------------------------------------------------------------------------

/// `leninU1(str)`: byte length in UTF-1, classified per Unicode code point.
fn len_in_u1(units: &JsUnits) -> usize {
    let mut len = 0;
    let mut index = 0;
    while index < units.len() {
        let cp = next_code_point(units, &mut index);
        len += if cp < 0xa0 {
            1
        } else if cp < 0x4016 {
            2
        } else if cp < 0x38e2e {
            3
        } else {
            5
        };
    }
    len
}

/// `rem(r)` from `toUTF1`.
fn u1_rem(r: u64) -> u8 {
    if r < 94 {
        (0x21 + r) as u8
    } else {
        (0x42 + r) as u8
    }
}

/// `toUTF1(str, bomify = false)`.
pub fn to_utf1(units: &JsUnits, bomify: bool) -> Vec<u8> {
    let bom = bomify && first_code_point(units) != Some(0xfeff);
    let mut out = Vec::with_capacity(len_in_u1(units) + if bom { 3 } else { 0 });
    if bom {
        out.extend_from_slice(&[0xf7, 0x64, 0x4c]);
    }

    let mut index = 0;
    while index < units.len() {
        let cp = next_code_point(units, &mut index) as u64;
        let len = if cp < 0xa0 {
            1
        } else if cp < 0x4016 {
            2
        } else if cp < 0x38e2e {
            3
        } else {
            5
        };

        match len {
            1 => out.push(cp as u8),
            2 => {
                let w = cp as i64 - 0x100;
                if w < 0 {
                    out.push(0xa0);
                    out.push((w + 0x100) as u8);
                } else {
                    let w = w as u64;
                    out.push((0xa1 + w / 190) as u8);
                    out.push(u1_rem(w % 190));
                }
            }
            3 => {
                let w = cp - 0x4016;
                out.push((0xf6 + w / (190 * 190)) as u8);
                out.push(u1_rem((w / 190) % 190));
                out.push(u1_rem(w % 190));
            }
            5 => {
                let w = cp - 0x38e2e;
                out.push((0xfc + w / (190 * 190 * 190 * 190)) as u8);
                out.push(u1_rem((w / (190 * 190 * 190)) % 190));
                out.push(u1_rem((w / (190 * 190)) % 190));
                out.push(u1_rem((w / 190) % 190));
                out.push(u1_rem(w % 190));
            }
            _ => unreachable!(),
        }
    }
    out
}

/// `fromUTF1(bytes)`.
pub fn from_utf1(bytes: &[u8]) -> Result<Vec<u16>, ConvertError> {
    let mut out = Vec::new();
    let mut run: u32 = 0;
    let mut cur: u64 = 0;

    for &byte in bytes {
        if run > 0 {
            if (byte & 0x7f) < 0x20 || byte == 0x20 || byte == 0x7f {
                return Err(ConvertError::range_error(
                    "input UTF-1 bytestring is (probably) malformed.",
                ));
            }
            run -= 1;
            let idx = if byte & 0x80 != 0 {
                (byte - 0x42) as u64
            } else {
                (byte - 0x21) as u64
            };
            cur += 190u64.pow(run) * idx;
            if run == 0 {
                push_code_point_checked(&mut out, cur)?;
                cur = 0;
            }
        } else if byte < 0xa0 {
            out.push(byte as u16);
        } else if byte == 0xa0 {
            cur = 0x42;
            run = 1;
        } else if byte <= 0xf5 {
            cur = 0x100 + 190 * (byte as u64 - 0xa1);
            run = 1;
        } else if byte <= 0xfb {
            cur = 0x4016 + 190 * 190 * (byte as u64 - 0xf6);
            run = 2;
        } else {
            cur = 0x38e2e + 190 * 190 * 190 * 190 * (byte as u64 - 0xfc);
            run = 4;
        }
    }

    if run != 0 {
        return Err(ConvertError::range_error(
            "input UTF-1 bytestring is truncated.",
        ));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// UTF-7
// ---------------------------------------------------------------------------

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn is_b64a(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/'
}

fn is_utf7_direct(unit: u16) -> bool {
    matches!(
        unit,
        0x09..=0x0a
            | 0x0d
            | 0x20
            | 0x27..=0x29
            | 0x2c..=0x3a
            | 0x3f
            | 0x41..=0x5a
            | 0x61..=0x7a
    )
}

fn is_utf7_optional(unit: u16) -> bool {
    matches!(
        unit,
        0x21..=0x26 | 0x2a | 0x3b..=0x3e | 0x40 | 0x5b | 0x5d..=0x7d
    )
}

fn is_utf7_valid_direct(byte: u8) -> bool {
    matches!(
        byte,
        0x09..=0x0a | 0x0d | 0x20..=0x2a | 0x2c..=0x5b | 0x5d..=0x7d
    )
}

/// Standard Base64 without `=` padding, as used by `Uint8Array.prototype.toBase64`.
fn base64_unpadded(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((bytes.len() * 4 + 2) / 3);
    let mut index = 0;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        let b0 = bytes[index];
        let b1 = if remaining > 1 { bytes[index + 1] } else { 0 };
        let b2 = if remaining > 2 { bytes[index + 2] } else { 0 };
        out.push(B64_ALPHABET[(b0 >> 2) as usize]);
        out.push(B64_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize]);
        if remaining == 1 {
            break;
        }
        out.push(B64_ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize]);
        if remaining == 2 {
            break;
        }
        out.push(B64_ALPHABET[(b2 & 0x3f) as usize]);
        index += 3;
    }
    out
}

/// `U7encode` for a pending run of UTF-16 code units (the `biginp < 0` / empty case yields nothing).
fn append_u7_run(out: &mut Vec<u8>, units: &[u16]) {
    if units.is_empty() {
        return;
    }
    let mut bytes = Vec::with_capacity(units.len() * 2);
    for &unit in units {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    out.push(b'+');
    out.extend_from_slice(&base64_unpadded(&bytes));
    out.push(b'-');
}

/// `toUTF7(str, { useO, withbom, asBytes: true })` for options supplied by the handler.
pub fn to_utf7(units: &JsUnits, use_o: bool, with_bom: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if with_bom && units.first().copied() != Some(0xfeff) {
        append_u7_run(&mut out, &[0xfeff]);
    }

    let mut pending: Vec<u16> = Vec::new();
    let mut index = 0;
    while index < units.len() {
        let start = index;
        let first = units[index];
        next_code_point(units, &mut index);
        let chunk = &units[start..index];
        let is_plus = chunk.len() == 1 && first == b'+' as u16;
        let direct =
            chunk.len() == 1 && (is_utf7_direct(first) || (use_o && is_utf7_optional(first)));
        if is_plus || direct {
            append_u7_run(&mut out, &pending);
            pending.clear();
            if is_plus {
                out.extend_from_slice(b"+-");
            } else {
                out.push(first as u8);
            }
        } else {
            pending.extend_from_slice(chunk);
        }
    }
    append_u7_run(&mut out, &pending);
    out
}

/// `U7decode(str)`: Base64 decode + big-endian UTF-16 code units, ignoring an odd trailing byte.
fn u7_decode(encoded: &[u8]) -> Result<Vec<u16>, ConvertError> {
    if encoded.len() % 4 == 1 {
        return Err(ConvertError::syntax_error(
            "The base64 input terminates with a single character, excluding padding (=).",
        ));
    }

    let mut bytes = Vec::with_capacity(encoded.len() * 3 / 4);
    let mut index = 0;
    while index + 4 <= encoded.len() {
        let vals = [
            b64_value(encoded[index]),
            b64_value(encoded[index + 1]),
            b64_value(encoded[index + 2]),
            b64_value(encoded[index + 3]),
        ];
        bytes.push((vals[0] << 2) | (vals[1] >> 4));
        bytes.push(((vals[1] & 0x0f) << 4) | (vals[2] >> 2));
        bytes.push(((vals[2] & 0x03) << 6) | vals[3]);
        index += 4;
    }
    match encoded.len() - index {
        0 => {}
        2 => {
            let v0 = b64_value(encoded[index]);
            let v1 = b64_value(encoded[index + 1]);
            bytes.push((v0 << 2) | (v1 >> 4));
        }
        3 => {
            let v0 = b64_value(encoded[index]);
            let v1 = b64_value(encoded[index + 1]);
            let v2 = b64_value(encoded[index + 2]);
            bytes.push((v0 << 2) | (v1 >> 4));
            bytes.push(((v1 & 0x0f) << 4) | (v2 >> 2));
        }
        _ => unreachable!(),
    }

    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push(((pair[0] as u16) << 8) | pair[1] as u16);
    }
    Ok(out)
}

fn b64_value(byte: u8) -> u8 {
    match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 0,
    }
}

/// `fromUTF7(bytes)` (a byte array is converted to one JS UTF-16 char per byte first).
pub fn from_utf7(bytes: &[u8]) -> Result<Vec<u16>, ConvertError> {
    let mut out = Vec::new();
    let mut pm = false;
    let mut bu: Vec<u8> = Vec::new();

    for &byte in bytes {
        let ch = byte as u16;
        if pm {
            if is_b64a(byte) {
                bu.push(byte);
            } else {
                pm = byte == b'+';
                if bu.is_empty() {
                    if byte == b'-' {
                        out.push(b'+' as u16);
                    } else if byte == b'+' {
                        // TS logs a warning and drops this plus; the next loop iteration
                        // still treats it as the start of an escape.
                    } else {
                        // `ctx?.log(...) || char` evaluates to `char`.
                        out.push(ch);
                    }
                } else {
                    let decoded = u7_decode(&bu)?;
                    out.extend_from_slice(&decoded);
                    if byte != b'-' && !pm {
                        out.push(ch);
                    }
                    bu.clear();
                }
            }
        } else if byte == b'+' {
            pm = true;
        } else {
            if !is_utf7_valid_direct(byte) {
                let character = char::from_u32(byte as u32).expect("byte is a scalar value");
                return Err(ConvertError::general(format!(
                    "invalid character: {character}"
                )));
            }
            out.push(ch);
        }
    }

    if pm && !bu.is_empty() {
        let decoded = u7_decode(&bu)?;
        out.extend_from_slice(&decoded);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// UTF-8-Mod
// ---------------------------------------------------------------------------

/// `LU85(str)`: byte length in UTF-8-Mod, classified per Unicode code point.
fn len_in_utf8_mod(units: &JsUnits) -> usize {
    let mut len = 0;
    let mut index = 0;
    while index < units.len() {
        let cp = next_code_point(units, &mut index);
        len += if cp < 0xa0 {
            1
        } else if cp < 0x400 {
            2
        } else if cp < 0x4000 {
            3
        } else if cp < 0x40000 {
            4
        } else {
            5
        };
    }
    len
}

/// `encodeUTF8Mod(str, usebom = false)`.
pub fn encode_utf8_mod(units: &JsUnits, use_bom: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(len_in_utf8_mod(units) + if use_bom { 4 } else { 0 });
    if use_bom {
        out.extend_from_slice(&[0xf1, 0xbf, 0xb7, 0xbf]);
    }

    let mut index = 0;
    while index < units.len() {
        let cp = next_code_point(units, &mut index);
        let len = if cp < 0xa0 {
            1
        } else if cp < 0x400 {
            2
        } else if cp < 0x4000 {
            3
        } else if cp < 0x40000 {
            4
        } else {
            5
        };
        match len {
            1 => out.push(cp as u8),
            2 => {
                let x = cp & 31;
                let y = cp >> 5;
                out.push((y | 192) as u8);
                out.push((x | 160) as u8);
            }
            3 => {
                let x = cp & 31;
                let y = (cp >> 5) & 31;
                let z = cp >> 10;
                out.push((z | 224) as u8);
                out.push((y | 160) as u8);
                out.push((x | 160) as u8);
            }
            4 => {
                let x = cp & 31;
                let y = (cp >> 5) & 31;
                let z = (cp >> 10) & 31;
                let w = cp >> 15;
                out.push((w | 240) as u8);
                out.push((z | 160) as u8);
                out.push((y | 160) as u8);
                out.push((x | 160) as u8);
            }
            5 => {
                let x = cp & 31;
                let y = (cp >> 5) & 31;
                let z = (cp >> 10) & 31;
                let w = (cp >> 15) & 31;
                let r = cp >> 20;
                out.push((r | 248) as u8);
                out.push((w | 160) as u8);
                out.push((z | 160) as u8);
                out.push((y | 160) as u8);
                out.push((x | 160) as u8);
            }
            _ => unreachable!(),
        }
    }
    out
}

/// `decodeUTF8Mod(bytes)`.
pub fn decode_utf8_mod(bytes: &[u8]) -> Result<Vec<u16>, ConvertError> {
    let mut out = Vec::new();
    let mut run: u32 = 0;
    let mut mil: u32 = 0;

    for &byte in bytes {
        let itb = (byte & 0xe0) >> 5;
        if run > 0 {
            if itb != 5 {
                return Err(ConvertError::general("expected continuation byte"));
            }
            run -= 1;
            mil += ((byte & 0x1f) as u32) << (5 * run);
            if run == 0 {
                push_code_point_checked(&mut out, mil as u64)?;
                mil = 0;
            }
        } else {
            if itb == 5 {
                return Err(ConvertError::general("unexpected continuation byte"));
            }
            if mil != 0 {
                push_code_point_checked(&mut out, mil as u64)?;
                mil = 0;
            }
            if itb <= 4 {
                out.push(byte as u16);
                continue;
            }
            if byte & 0x20 == 0 {
                run = 1;
                mil = ((byte & 0x1f) as u32) << 5;
            } else if byte & 0x10 == 0 {
                run = 2;
                mil = ((byte & 0x0f) as u32) << 10;
            } else if byte & 0x08 == 0 {
                run = 3;
                mil = ((byte & 0x07) as u32) << 15;
            } else if byte & 0x04 == 0 {
                run = 4;
                mil = ((byte & 0x03) as u32) << 20;
            } else {
                return Err(ConvertError::general("invalid lead byte"));
            }
        }
    }

    if run != 0 {
        return Err(ConvertError::general("expected continuation byte"));
    }
    if mil != 0 {
        push_code_point_checked(&mut out, mil as u64)?;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// UTF-EBCDIC
// ---------------------------------------------------------------------------

#[rustfmt::skip]
const TO_EBCDIC: [u8; 256] = [
    0x00,0x01,0x02,0x03,0x37,0x2d,0x2e,0x2f,0x16,0x05,0x15,0x0b,0x0c,0x0d,0x0e,0x0f,
    0x10,0x11,0x12,0x13,0x3c,0x3d,0x32,0x26,0x18,0x19,0x3f,0x27,0x1c,0x1d,0x1e,0x1f,
    0x40,0x5a,0x7f,0x7b,0x5b,0x6c,0x50,0x7d,0x4d,0x5d,0x5c,0x4e,0x6b,0x60,0x4b,0x61,
    0xf0,0xf1,0xf2,0xf3,0xf4,0xf5,0xf6,0xf7,0xf8,0xf9,0x7a,0x5e,0x4c,0x7e,0x6e,0x6f,
    0x7c,0xc1,0xc2,0xc3,0xc4,0xc5,0xc6,0xc7,0xc8,0xc9,0xd1,0xd2,0xd3,0xd4,0xd5,0xd6,
    0xd7,0xd8,0xd9,0xe2,0xe3,0xe4,0xe5,0xe6,0xe7,0xe8,0xe9,0xad,0xe0,0xbd,0x5f,0x6d,
    0x79,0x81,0x82,0x83,0x84,0x85,0x86,0x87,0x88,0x89,0x91,0x92,0x93,0x94,0x95,0x96,
    0x97,0x98,0x99,0xa2,0xa3,0xa4,0xa5,0xa6,0xa7,0xa8,0xa9,0xc0,0x4f,0xd0,0xa1,0x07,
    0x20,0x21,0x22,0x23,0x24,0x25,0x06,0x17,0x28,0x29,0x2a,0x2b,0x2c,0x09,0x0a,0x1b,
    0x30,0x31,0x1a,0x33,0x34,0x35,0x36,0x08,0x38,0x39,0x3a,0x3b,0x04,0x14,0x3e,0xff,
    0x41,0x42,0x43,0x44,0x45,0x46,0x47,0x48,0x49,0x4a,0x51,0x52,0x53,0x54,0x55,0x56,
    0x57,0x58,0x59,0x62,0x63,0x64,0x65,0x66,0x67,0x68,0x69,0x6a,0x70,0x71,0x72,0x73,
    0x74,0x75,0x76,0x77,0x78,0x80,0x8a,0x8b,0x8c,0x8d,0x8e,0x8f,0x90,0x9a,0x9b,0x9c,
    0x9d,0x9e,0x9f,0xa0,0xaa,0xab,0xac,0xae,0xaf,0xb0,0xb1,0xb2,0xb3,0xb4,0xb5,0xb6,
    0xb7,0xb8,0xb9,0xba,0xbb,0xbc,0xbe,0xbf,0xca,0xcb,0xcc,0xcd,0xce,0xcf,0xda,0xdb,
    0xdc,0xdd,0xde,0xdf,0xe1,0xea,0xeb,0xec,0xed,0xee,0xef,0xfa,0xfb,0xfc,0xfd,0xfe,
];

const fn invert_ebcdic() -> [u8; 256] {
    let mut inverse = [0u8; 256];
    let mut index = 0;
    while index < 256 {
        inverse[TO_EBCDIC[index] as usize] = index as u8;
        index += 1;
    }
    inverse
}

const FROM_EBCDIC: [u8; 256] = invert_ebcdic();

/// `encodeUTFEBCDIC(str, addBOM = false)`.
pub fn encode_utf_ebcdic(units: &JsUnits, add_bom: bool) -> Vec<u8> {
    encode_utf8_mod(units, add_bom)
        .into_iter()
        .map(|byte| TO_EBCDIC[byte as usize])
        .collect()
}

/// `decodeUTFEBCDIC(bytes)`.
pub fn decode_utf_ebcdic(bytes: &[u8]) -> Result<Vec<u16>, ConvertError> {
    let mapped: Vec<u8> = bytes
        .iter()
        .map(|&byte| FROM_EBCDIC[byte as usize])
        .collect();
    decode_utf8_mod(&mapped)
}
