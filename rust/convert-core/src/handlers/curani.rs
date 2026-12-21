//! Port of `src/handlers/curani.ts`: converts between Windows `.ani`, `.cur` and `.ico`.

use crate::common::change_ext;
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn four_cc(bytes: &[u8], offset: usize) -> &[u8] {
    &bytes[offset..offset + 4]
}

/// Walks the RIFF chunks of an `.ani` and returns the data of the first `icon` chunk.
fn find_first_ani_icon(bytes: &[u8]) -> Result<Vec<u8>, ConvertError> {
    if bytes.len() < 12 || four_cc(bytes, 0) != b"RIFF" || four_cc(bytes, 8) != b"ACON" {
        return Err(ConvertError::general("Not a RIFF ACON (.ani) file."));
    }

    fn walk(bytes: &[u8], start: u64, end: u64) -> Option<Vec<u8>> {
        let mut offset = start;
        while offset + 8 <= end {
            let offset_usize = usize::try_from(offset).ok()?;
            let id = four_cc(bytes, offset_usize);
            let size = read_u32_le(bytes, offset_usize + 4) as u64;
            let data_start = offset + 8;
            let data_end = (data_start + size).min(end);
            if id == b"icon" {
                return Some(bytes[data_start as usize..data_end as usize].to_vec());
            }
            if id == b"LIST" && data_end - data_start >= 4 {
                if let Some(found) = walk(bytes, data_start + 4, data_end) {
                    return Some(found);
                }
            }
            offset = data_start + size + (size & 1);
        }
        None
    }

    match walk(bytes, 12, bytes.len() as u64) {
        Some(icon) => Ok(icon),
        None => Err(ConvertError::general(
            "Couldn't find an icon frame in the .ani file.",
        )),
    }
}

/// Wraps a `.cur` file into a single-frame `.ani`.
fn build_single_frame_ani(cur: &[u8]) -> Vec<u8> {
    let pad = cur.len() & 1;
    let anih_size = 36u32;
    let list_size = (4 + 8 + cur.len() + pad) as u32;
    let riff_size = 4 + (8 + anih_size) + (8 + list_size);
    let mut out = vec![0u8; (8 + riff_size) as usize];

    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    out[8..12].copy_from_slice(b"ACON");
    out[12..16].copy_from_slice(b"anih");
    out[16..20].copy_from_slice(&anih_size.to_le_bytes());
    out[20..24].copy_from_slice(&anih_size.to_le_bytes()); // cbSize
    out[24..28].copy_from_slice(&1u32.to_le_bytes()); // nFrames
    out[28..32].copy_from_slice(&1u32.to_le_bytes()); // nSteps
    // iWidth, iHeight, iBitCount, iPlanes stay 0
    out[48..52].copy_from_slice(&11u32.to_le_bytes()); // iDispRate (jiffies)
    out[52..56].copy_from_slice(&1u32.to_le_bytes()); // flags: AF_ICON
    out[56..60].copy_from_slice(b"LIST");
    out[60..64].copy_from_slice(&list_size.to_le_bytes());
    out[64..68].copy_from_slice(b"fram");
    out[68..72].copy_from_slice(b"icon");
    out[72..76].copy_from_slice(&(cur.len() as u32).to_le_bytes());
    out[76..76 + cur.len()].copy_from_slice(cur);
    out
}

/// Port of `curaniHandler`.
pub struct CurAniHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl CurAniHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::ani().builder("ani").from_to(true, true),
            formats::cur().builder("cur").from_to(true, true),
            formats::ico().builder("ico").from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("curani", supported),
            ready: false,
        }
    }
}

impl Default for CurAniHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for CurAniHandler {
    fn definition(&self) -> &HandlerDefinition {
        &self.definition
    }

    fn is_ready(&self) -> bool {
        self.ready
    }

    fn init(&mut self) -> Result<(), ConvertError> {
        self.ready = true;
        Ok(())
    }

    fn do_convert(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        let mut output_files = Vec::with_capacity(input_files.len());

        for file in input_files {
            let mut new_file_bytes = file.bytes.clone();

            if input_format.internal == "ani" {
                if output_format.internal == "cur" {
                    new_file_bytes = find_first_ani_icon(&new_file_bytes)?;
                } else if output_format.internal == "ico" {
                    return Err(ConvertError::type_error(
                        "Refuse to convert from .ani directly to .ico; must use .cur as an intermediary.",
                    ));
                } else {
                    return Err(ConvertError::type_error(format!(
                        "Unsupported output format: {}",
                        output_format.internal
                    )));
                }
            } else if input_format.internal == "cur" {
                if output_format.internal == "ani" {
                    new_file_bytes = build_single_frame_ani(&new_file_bytes);
                } else if output_format.internal == "ico" {
                    // 1 for ICO, 2 for CUR
                    if let Some(byte) = new_file_bytes.get_mut(2) {
                        *byte = 1;
                    }
                    let images_present = new_file_bytes.get(4).copied().map(usize::from);
                    if let Some(images_present) = images_present {
                        for counter in 0..images_present {
                            let base = 10 + counter * 16;
                            // Out-of-range typed array stores are silently ignored in JS.
                            for (offset, value) in [1u8, 0, 0, 0].into_iter().enumerate() {
                                if let Some(byte) = new_file_bytes.get_mut(base + offset) {
                                    *byte = value;
                                }
                            }
                        }
                    }
                } else {
                    return Err(ConvertError::type_error(format!(
                        "Unsupported output format: {}",
                        output_format.internal
                    )));
                }
            } else if input_format.internal == "ico" {
                if output_format.internal == "ani" {
                    return Err(ConvertError::type_error(
                        "Refuse to convert from .ico directly to .ani; must use .cur as an intermediary.",
                    ));
                } else if output_format.internal == "cur" {
                    // 1 for ICO, 2 for CUR
                    if let Some(byte) = new_file_bytes.get_mut(2) {
                        *byte = 2;
                    }
                    // `read_lendian(byte4, byte5)`: a missing byte makes the count NaN, and
                    // `counter < NaN` is always false.
                    let images_present = match (
                        new_file_bytes.get(4).copied(),
                        new_file_bytes.get(5).copied(),
                    ) {
                        (Some(low), Some(high)) => Some(usize::from(low) + usize::from(high) * 256),
                        _ => None,
                    };
                    if let Some(images_present) = images_present {
                        for counter in 0..images_present {
                            let base = 10 + counter * 16;
                            for offset in 0..4 {
                                if let Some(byte) = new_file_bytes.get_mut(base + offset) {
                                    *byte = 0;
                                }
                            }
                        }
                    }
                } else {
                    return Err(ConvertError::type_error(format!(
                        "Unsupported output format: {}",
                        output_format.internal
                    )));
                }
            } else {
                return Err(ConvertError::type_error(format!(
                    "Unsupported input format: {}",
                    input_format.internal
                )));
            }

            output_files.push(FileData {
                name: change_ext(&file.name, &output_format.extension, ""),
                path: None,
                bytes: new_file_bytes,
            });
        }

        Ok(output_files)
    }
}
