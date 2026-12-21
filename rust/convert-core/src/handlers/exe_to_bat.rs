//! Port of `src/handlers/exeToBat.ts`: wraps an EXE's bytes in a certutil batch script.

use crate::common::{encode, strip_ext};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

const EXE_MIME: &str = "application/vnd.microsoft.portable-executable";

/// `Buffer.from(bytes).toString("base64")`.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// `generateBatchWrapper(exeName, payload)`.
fn generate_batch_wrapper(exe_name: &str, payload: &str) -> String {
    let out_exe_name = exe_name.replace('%', "%%");
    format!(
        r#"@echo off
setlocal

:: Auto-generated EXE-embedded batch
:: Reconstructs and runs {exe_name}

set "outExe=%TEMP%\{out_exe_name}.exe"
set "b64file=%TEMP%\payload.b64"
set "selfBat=%~f0"

echo Extracting payload to %b64file%...

:: Clean up existing files
if exist "%b64file%" del "%b64file%"
if exist "%outExe%" del "%outExe%"

:: Fast extraction using PowerShell
:: Paths go through the environment, so quotes in them cannot break the PowerShell command
powershell -NoProfile -Command "$lines = Get-Content -LiteralPath $env:selfBat; $start = $lines.IndexOf('-----BEGIN PAYLOAD-----') + 1; $end = $lines.IndexOf('-----END PAYLOAD-----'); $payload = $lines[$start..($end-1)]; Set-Content -LiteralPath $env:b64file -Value $payload -Encoding ASCII"

:: Debug: Check if payload was extracted
if exist "%b64file%" (
  echo Payload extracted successfully
  for %%i in ("%b64file%") do echo Payload size: %%~zi bytes
) else (
  echo ERROR: Payload extraction failed
  exit /b 1
)

echo Decoding using certutil...
certutil -decode "%b64file%" "%outExe%"

:: Debug: Check certutil result
if %errorlevel% equ 0 (
  echo Certutil decoding successful
) else (
  echo ERROR: Certutil failed with error code %errorlevel%
  echo Checking payload content...
  type "%b64file%" | find /C "TV" >nul
  if errorlevel 1 (
    echo ERROR: Payload does not appear to be valid base64
  ) else (
    echo Payload appears to be base64 but certutil failed
  )
)

if exist "%outExe%" (
  echo Running %outExe%...
  start "" "%outExe%"
) else (
  echo ERROR: reconstruction failed.
)

exit /b 0

-----BEGIN PAYLOAD-----
{payload}
-----END PAYLOAD-----"#
    )
}

/// Port of `exeToBatHandler`.
pub struct ExeToBatHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl ExeToBatHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::exe().builder("exe").from(),
            formats::batch().builder("bat").lossless().to(),
        ];
        Self {
            definition: HandlerDefinition::with_formats("exeToBat", supported),
            ready: false,
        }
    }
}

impl Default for ExeToBatHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for ExeToBatHandler {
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
        if input_format.mime != EXE_MIME || output_format.mime != formats::batch().mime {
            return Err(ConvertError::type_error(
                "This handler only supports EXE to BAT conversion",
            ));
        }

        let mut results = Vec::with_capacity(input_files.len());
        for file in input_files {
            let exe_name = strip_ext(&file.name);
            let bat_name = format!("{exe_name}.bat");
            let payload = base64(&file.bytes);
            let bat_content = generate_batch_wrapper(exe_name, &payload);
            let bat_bytes = encode(&bat_content);
            results.push(FileData {
                name: bat_name,
                path: None,
                bytes: bat_bytes,
            });
        }
        Ok(results)
    }
}
