#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match hitokoto_api::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Once tracing is installed, bootstrap reports fatal errors to both sinks.
            if matches!(
                error,
                hitokoto_api::Error::Configuration { .. } | hitokoto_api::Error::Logging { .. }
            ) {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}
