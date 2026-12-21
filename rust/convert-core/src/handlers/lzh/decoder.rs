//! Port of `src/handlers/lzh/decoder.ts`: LZH/LHA archive decoder.
//!
//! Implements LHA archive parsing and the simplified LH1 / LH5-family decompression of the
//! source. Error kinds and messages mirror `src/errors.ts` / the original decoder.

use crate::common::decode;
use crate::errors::ConvertError;
use chrono::{DateTime, Duration, Local, LocalResult, NaiveDate, TimeZone};

/// One entry extracted from an LZH/LHA archive (`LHAFile`).
#[derive(Debug, Clone, PartialEq)]
pub struct LHAFile {
    pub filename: String,
    pub original_size: i64,
    pub compressed_size: i64,
    pub timestamp: DateTime<Local>,
    pub crc: u16,
    pub method: String,
    pub os: u8,
    pub data: Vec<u8>,
}

/// Removes control characters `[\x00-\x1F\x7F]` like the source's `replace` calls.
fn strip_control_chars(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(*c, '\u{0000}'..='\u{001f}' | '\u{007f}'))
        .collect()
}

/// JavaScript `String.prototype.trim` (WhiteSpace + LineTerminator; unlike Rust's `trim`,
/// removes U+FEFF and keeps U+0085).
fn js_trim(text: &str) -> &str {
    fn is_js_whitespace(c: char) -> bool {
        matches!(
            c,
            '\u{0009}'
                | '\u{000a}'
                | '\u{000b}'
                | '\u{000c}'
                | '\u{000d}'
                | '\u{0020}'
                | '\u{00a0}'
                | '\u{1680}'
                | '\u{2000}'
                ..='\u{200a}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202f}'
                    | '\u{205f}'
                    | '\u{3000}'
                    | '\u{feff}'
        )
    }
    text.trim_matches(is_js_whitespace)
}

/// LZH/LHA archive decoder.
pub struct LZHDecoder<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> LZHDecoder<'a> {
    /// `new LZHDecoder(data)`
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    fn read_byte(&mut self) -> Result<u8, ConvertError> {
        if self.offset >= self.data.len() {
            return Err(ConvertError::eof("Unexpected end of file."));
        }
        let byte = self.data[self.offset];
        self.offset += 1;
        Ok(byte)
    }

    fn read_word(&mut self) -> Result<u16, ConvertError> {
        let low = self.read_byte()? as u32;
        let high = self.read_byte()? as u32;
        Ok((low | (high << 8)) as u16)
    }

    /// `readDWord()`: `low | (high << 16)`, a signed 32-bit JS bitwise result.
    fn read_dword(&mut self) -> Result<i64, ConvertError> {
        let low = self.read_word()? as i32;
        let high = self.read_word()? as i32;
        Ok((low | (high << 16)) as i64)
    }

    fn read_bytes(&mut self, length: usize) -> Result<Vec<u8>, ConvertError> {
        if self.offset.saturating_add(length) > self.data.len() {
            return Err(ConvertError::eof("Unexpected end of file."));
        }
        let result = self.data[self.offset..self.offset + length].to_vec();
        self.offset += length;
        Ok(result)
    }

    /// Like `readBytes`, but for skip counts that come from a 16-bit header field minus a
    /// constant: a negative count cannot be represented by a slice, and the source would move
    /// the cursor backwards into the header it just parsed. Treat it as truncation instead.
    fn skip_bytes(&mut self, length: i64) -> Result<(), ConvertError> {
        if length < 0 || self.offset as i64 + length > self.data.len() as i64 {
            return Err(ConvertError::eof("Unexpected end of file."));
        }
        self.offset += length as usize;
        Ok(())
    }

    fn read_string(&mut self, length: usize) -> Result<String, ConvertError> {
        let bytes = self.read_bytes(length)?;
        // Find the first null byte
        let actual_length = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        // Only decode up to the null terminator
        let valid_bytes = &bytes[..actual_length];
        let text = decode(valid_bytes);
        // Remove any remaining null bytes and control characters
        Ok(strip_control_chars(&text))
    }

    /// Parse the LHA archive and extract all files. If the archive is damaged, returns the
    /// files before the damage and reports it through `warn`, or errors if there are none.
    pub fn extract_all(
        &mut self,
        mut warn: Option<&mut dyn FnMut(&str)>,
    ) -> Result<Vec<LHAFile>, ConvertError> {
        let mut files: Vec<LHAFile> = Vec::new();

        while self.offset < self.data.len() {
            match self.read_header() {
                Ok(Some(file)) => files.push(file),
                Ok(None) => break,
                Err(error) => {
                    let damaged = error.is_damaged_archive_error();
                    if !damaged || files.is_empty() {
                        return Err(error);
                    }
                    if let Some(warn) = warn.as_deref_mut() {
                        warn(&format!(
                            "Archive is damaged, only got the first {} file(s): {}",
                            files.len(),
                            error.message()
                        ));
                    }
                    break;
                }
            }
        }

        Ok(files)
    }

    fn read_header(&mut self) -> Result<Option<LHAFile>, ConvertError> {
        if self.offset >= self.data.len() {
            return Ok(None);
        }

        let header_size = self.read_byte()?;
        if header_size == 0 {
            return Ok(None); // End of archive
        }

        let _header_checksum = self.read_byte()?;

        // Read method (5 bytes)
        let method = self.read_string(5)?;

        // Validate method string
        if !method.starts_with("-lh") && !method.starts_with("-lz") && method != "-lhd-" {
            return Err(ConvertError::bad_magic("Invalid LZH entry header."));
        }

        // Read compressed size
        let compressed_size = self.read_dword()?;

        // Read original size
        let original_size = self.read_dword()?;

        // Sanity check sizes
        if original_size > 100 * 1024 * 1024 {
            return Err(ConvertError::general(format!(
                "LZH entry is too large ({original_size} bytes)."
            )));
        }

        // Read timestamp (MS-DOS format)
        let dos_time = self.read_word()?;
        let dos_date = self.read_word()?;
        let timestamp = Self::dos_date_time_to_date(dos_date, dos_time);

        // Read attributes
        let _attributes = self.read_byte()?;

        // Read level
        let level = self.read_byte()?;

        // Read filename length
        let filename_length = self.read_byte()? as usize;

        // Read filename
        let filename = self.read_string(filename_length)?;

        // Read CRC
        let crc = self.read_word()?;

        // Read OS type
        let mut os: u8 = 0;
        if level >= 1 {
            os = self.read_byte()?;
        }

        // Skip extended headers based on level
        if level == 1 {
            // Level 1 has extended headers
            loop {
                let ext_size = self.read_word()? as i64;
                if ext_size == 0 {
                    break;
                }
                self.skip_bytes(ext_size - 2)?; // Skip extended header data
            }
        } else if level == 2 {
            // Level 2 has different header structure
            let total_header_size = self.read_word()? as i64;
            if total_header_size > header_size as i64 {
                self.skip_bytes(total_header_size - header_size as i64 - 2)?;
            }
        }

        // Read compressed data
        let available = self.data.len() as i64 - self.offset as i64;
        if compressed_size > available || compressed_size < 0 {
            return Err(ConvertError::eof(format!(
                "Compressed data extends beyond file bounds: need {compressed_size} bytes, only {available} available"
            )));
        }

        let compressed_data = self.read_bytes(compressed_size as usize)?;

        // Decompress the data
        let decompressed_data: Vec<u8> = if method == "-lh0-" {
            // No compression
            compressed_data
        } else if method == "-lh1-" {
            // LH1 (4KB dictionary, old method)
            decompress_lh1(&compressed_data, original_size)?
        } else if method == "-lh4-" || method == "-lh5-" || method == "-lh6-" || method == "-lh7-" {
            // LH4/5/6/7 (modern methods with different dictionary sizes)
            decompress_lh5(&compressed_data, original_size)?
        } else if method == "-lhd-" {
            // Directory entry
            Vec::new()
        } else {
            return Err(ConvertError::general(format!(
                "Unsupported LZH compression method: {method}"
            )));
        };

        // Sanitize filename to ensure it's valid UTF-8 without null bytes
        let cleaned = strip_control_chars(&filename);
        let trimmed = js_trim(&cleaned);
        let sanitized_filename = if trimmed.is_empty() {
            "unnamed".to_string()
        } else {
            trimmed.to_string()
        };

        Ok(Some(LHAFile {
            filename: sanitized_filename,
            original_size,
            compressed_size,
            timestamp,
            crc,
            method,
            os,
            data: decompressed_data,
        }))
    }

    /// `new Date(year, month, day, hour, minute, second)` in local time, where `month` is the
    /// raw zero-based field value read from the header (including the source's off-by-one
    /// handling) and out-of-range components roll over like the `Date` constructor.
    fn dos_date_time_to_date(dos_date: u16, dos_time: u16) -> DateTime<Local> {
        let year = 1980 + ((dos_date >> 9) & 0x7f) as i32;
        let month = (((dos_date >> 5) & 0x0f) as i32) - 1;
        let day = (dos_date & 0x1f) as i64;
        let hour = ((dos_time >> 11) & 0x1f) as i64;
        let minute = ((dos_time >> 5) & 0x3f) as i64;
        let second = ((dos_time & 0x1f) * 2) as i64;

        // Normalize year/month like the Date constructor (month may be -1..14).
        let total_months = year as i64 * 12 + month as i64;
        let normalized_year = total_months.div_euclid(12) as i32;
        let normalized_month0 = total_months.rem_euclid(12) as u32;
        let first_of_month = NaiveDate::from_ymd_opt(normalized_year, normalized_month0 + 1, 1)
            .expect("normalized year/month are in range");
        let date = first_of_month + Duration::days(day - 1);
        let naive = date.and_hms_opt(0, 0, 0).expect("midnight exists")
            + Duration::seconds(hour * 3600 + minute * 60 + second);

        match Local.from_local_datetime(&naive) {
            LocalResult::Single(dt) => dt,
            // `new Date` resolves repeated wall-clock times to the earlier instant.
            LocalResult::Ambiguous(earliest, _latest) => earliest,
            LocalResult::None => {
                // Non-existent wall-clock time in a DST gap: JavaScript moves it forward by
                // the gap size. Applying the offset from 24 hours earlier does the same for
                // ordinary one-hour transitions.
                let offset = *Local
                    .from_utc_datetime(&(naive - Duration::days(1)))
                    .offset();
                match offset.from_local_datetime(&naive).earliest() {
                    Some(dt) => dt.with_timezone(&Local),
                    None => Local.from_utc_datetime(&(naive - Duration::hours(1))),
                }
            }
        }
    }
}

/// Decompress LH1 format (LZSS with 4KB dictionary).
fn decompress_lh1(compressed: &[u8], original_size: i64) -> Result<Vec<u8>, ConvertError> {
    if original_size < 0 {
        return Err(ConvertError::general(format!(
            "Invalid typed array length: {original_size}"
        )));
    }
    struct Bits<'b> {
        compressed: &'b [u8],
        in_pos: usize,
        bit_buffer: u32,
        bit_count: u32,
    }
    impl Bits<'_> {
        fn get_bit(&mut self) -> u32 {
            if self.bit_count == 0 {
                if self.in_pos >= self.compressed.len() {
                    return 0;
                }
                self.bit_buffer = self.compressed[self.in_pos] as u32;
                self.in_pos += 1;
                self.bit_count = 8;
            }
            let bit = self.bit_buffer & 1;
            self.bit_buffer >>= 1;
            self.bit_count -= 1;
            bit
        }

        fn get_bits(&mut self, n: u32) -> u32 {
            let mut value = 0u32;
            for i in 0..n {
                value |= self.get_bit() << i;
            }
            value
        }
    }

    let original_size = original_size as usize;
    let mut output = vec![0u8; original_size];
    let mut dictionary = [0u8; 4096];
    let mut out_pos: usize = 0;
    let mut dict_pos: usize = 0;
    let mut bits = Bits {
        compressed,
        in_pos: 0,
        bit_buffer: 0,
        bit_count: 0,
    };

    while out_pos < original_size && bits.in_pos < compressed.len() {
        if bits.get_bit() != 0 {
            // Literal byte
            let byte = bits.get_bits(8) as u8;
            output[out_pos] = byte;
            out_pos += 1;
            dictionary[dict_pos] = byte;
            dict_pos = (dict_pos + 1) & 4095;
        } else {
            // Match
            let position = bits.get_bits(12) as usize;
            let length = bits.get_bits(4) as usize + 3;

            for _ in 0..length {
                if out_pos >= original_size {
                    break;
                }
                let byte = dictionary[position];
                output[out_pos] = byte;
                out_pos += 1;
                dictionary[dict_pos] = byte;
                dict_pos = (dict_pos + 1) & 4095;
            }
        }
    }

    Ok(output)
}

/// Decompress LH5/6/7 format (simplified LZSS huffman-family stand-in from the source).
fn decompress_lh5(compressed: &[u8], original_size: i64) -> Result<Vec<u8>, ConvertError> {
    if original_size < 0 {
        return Err(ConvertError::general(format!(
            "Invalid typed array length: {original_size}"
        )));
    }
    let original_size = original_size as usize;
    // This is a simplified version
    // Full implementation would require proper Huffman tree decoding
    let mut output = vec![0u8; original_size];
    const WINDOW_SIZE: usize = 8192; // 8KB for LH5
    let mut window = [0u8; WINDOW_SIZE];
    let mut out_pos: usize = 0;
    let mut window_pos: usize = 0;
    let mut in_pos: usize = 0;

    // Simplified LZSS decompression without proper Huffman
    while out_pos < original_size && in_pos < compressed.len() {
        let flag = compressed[in_pos];
        in_pos += 1;

        for bit in 0..8u32 {
            if !(out_pos < original_size && in_pos < compressed.len()) {
                break;
            }
            if flag & (1 << bit) != 0 {
                // Literal
                let byte = compressed[in_pos];
                in_pos += 1;
                output[out_pos] = byte;
                out_pos += 1;
                window[window_pos] = byte;
                window_pos = (window_pos + 1) % WINDOW_SIZE;
            } else {
                // Match
                if in_pos + 1 >= compressed.len() {
                    break;
                }
                let byte1 = compressed[in_pos] as usize;
                in_pos += 1;
                let byte2 = compressed[in_pos] as usize;
                in_pos += 1;
                let offset = ((byte2 & 0xf0) << 4) | byte1;
                let length = (byte2 & 0x0f) + 3;

                for _ in 0..length {
                    if out_pos >= original_size {
                        break;
                    }
                    let pos = (window_pos + WINDOW_SIZE - offset) % WINDOW_SIZE;
                    let byte = window[pos];
                    output[out_pos] = byte;
                    out_pos += 1;
                    window[window_pos] = byte;
                    window_pos = (window_pos + 1) % WINDOW_SIZE;
                }
            }
        }
    }

    Ok(output)
}
