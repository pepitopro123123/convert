//! Port of `src/handlers/lzh/encoder.ts`: LZH/LHA archive encoder (store method `-lh0-`).

use crate::common::encode;
use chrono::{DateTime, Datelike, Local, Timelike};

/// Input of [`LZHEncoder::create`] (`LHAFileInput`).
#[derive(Debug, Clone)]
pub struct LHAFileInput {
    pub filename: String,
    pub data: Vec<u8>,
    pub timestamp: Option<DateTime<Local>>,
}

/// LZH/LHA archive encoder. Creates LHA archive files.
#[derive(Debug, Clone, Default)]
pub struct LZHEncoder {
    output: Vec<Vec<u8>>,
}

impl LZHEncoder {
    /// `new LZHEncoder()`
    pub fn new() -> Self {
        Self { output: Vec::new() }
    }

    /// Create an LHA archive from multiple files.
    pub fn create(&mut self, files: &[LHAFileInput]) -> Vec<u8> {
        self.output = Vec::new();

        for file in files {
            self.write_file_header(file);
        }

        // Write end marker (0x00)
        self.output.push(vec![0x00]);

        // Concatenate all chunks
        let total_length: usize = self.output.iter().map(|chunk| chunk.len()).sum();
        let mut result = Vec::with_capacity(total_length);
        for chunk in &self.output {
            result.extend_from_slice(chunk);
        }
        result
    }

    fn write_file_header(&mut self, file: &LHAFileInput) {
        let timestamp = file.timestamp.clone().unwrap_or_else(Local::now);
        let method = "-lh0-"; // Store method (no compression)
        let compressed_data = &file.data;
        let original_size = file.data.len();
        let compressed_size = compressed_data.len();
        let crc = calculate_crc16(&file.data);

        // Prepare filename (ensure it's not too long)
        let mut filename = file.filename.clone();
        let mut filename_bytes = encode(&filename);
        while filename_bytes.len() > 233 {
            // Array.from(filename).slice(0, -1).join("") drops the last code point.
            filename.pop();
            filename_bytes = encode(&filename);
        }
        let filename_length = filename_bytes.len();

        // Calculate header size (level 0)
        // 2 (header size + checksum) + 5 (method) + 4 (comp size) + 4 (orig size) +
        // 2 (time) + 2 (date) + 1 (attr) + 1 (level) + 1 (name len) + name + 2 (crc)
        let base_header_size = 2 + 5 + 4 + 4 + 2 + 2 + 1 + 1 + 1 + filename_length + 2;
        let header_size = base_header_size - 2; // Size doesn't include the size byte itself and checksum

        let mut header = vec![0u8; base_header_size];
        let mut offset = 0usize;

        // Header size
        header[offset] = header_size as u8;
        offset += 1;

        // Header checksum (calculate later)
        let checksum_offset = offset;
        header[offset] = 0;
        offset += 1;

        // Method
        let method_bytes = encode(method);
        header[offset..offset + 5].copy_from_slice(&method_bytes);
        offset += 5;

        // Compressed size
        write_dword(&mut header, offset, compressed_size as u64);
        offset += 4;

        // Original size
        write_dword(&mut header, offset, original_size as u64);
        offset += 4;

        // MS-DOS timestamp
        let dos_time = date_to_dos_time(timestamp);
        write_word(&mut header, offset, dos_time.time);
        offset += 2;
        write_word(&mut header, offset, dos_time.date);
        offset += 2;

        // Attributes (0x20 = archive bit)
        header[offset] = 0x20;
        offset += 1;

        // Level (0)
        header[offset] = 0x00;
        offset += 1;

        // Filename length
        header[offset] = filename_length as u8;
        offset += 1;

        // Filename
        let take = filename_length.min(filename_bytes.len());
        header[offset..offset + take].copy_from_slice(&filename_bytes[..take]);
        offset += filename_length;

        // CRC-16
        write_word(&mut header, offset, crc);
        offset += 2;
        debug_assert_eq!(offset, base_header_size);

        // Calculate and set header checksum
        header[checksum_offset] = calculate_header_checksum(&header, 2, header_size);

        // Write header
        self.output.push(header);

        // Write compressed data
        self.output.push(compressed_data.clone());
    }
}

fn write_word(buffer: &mut [u8], offset: usize, value: u16) {
    buffer[offset] = (value & 0xff) as u8;
    buffer[offset + 1] = ((value >> 8) & 0xff) as u8;
}

fn write_dword(buffer: &mut [u8], offset: usize, value: u64) {
    buffer[offset] = (value & 0xff) as u8;
    buffer[offset + 1] = ((value >> 8) & 0xff) as u8;
    buffer[offset + 2] = ((value >> 16) & 0xff) as u8;
    buffer[offset + 3] = ((value >> 24) & 0xff) as u8;
}

struct DosTime {
    date: u16,
    time: u16,
}

fn date_to_dos_time(date: DateTime<Local>) -> DosTime {
    let year = date.year().clamp(1980, 2107) as i32;
    let month = date.month() as i32;
    let day = date.day() as i32;
    let hour = date.hour() as i32;
    let minute = date.minute() as i32;
    let second = date.second() as i32 / 2;

    let dos_date = ((year - 1980) << 9) | (month << 5) | day;
    let dos_time = (hour << 11) | (minute << 5) | second;

    DosTime {
        date: dos_date as u16,
        time: dos_time as u16,
    }
}

fn calculate_header_checksum(header: &[u8], start: usize, length: usize) -> u8 {
    let mut sum: u32 = 0;
    for &byte in &header[start..start + length] {
        sum += byte as u32;
    }
    (sum & 0xff) as u8
}

/// CRC-16/ARC (reflected polynomial 0xA001, init 0), as used by LHA.
pub fn calculate_crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;

    for &byte in data {
        crc ^= byte as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            };
        }
    }

    crc
}
