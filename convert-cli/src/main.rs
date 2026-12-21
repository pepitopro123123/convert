//! `convert` binary: delegates to `convert_cli::run` and maps errors to exit codes.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match convert_cli::run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !error.reported {
                eprintln!("error: {}", error.message);
            }
            ExitCode::from(error.exit_code() as u8)
        }
    }
}
