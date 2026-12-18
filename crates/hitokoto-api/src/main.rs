#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match hitokoto_api::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
