//! The `quay` command, which runs Quay's terminal client.
use std::process::ExitCode;

use shoal_protocol::env::Environment;

fn main() -> ExitCode {
    match quay_tui::run(&Environment::inherited()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("quay: {error:#}");
            ExitCode::FAILURE
        }
    }
}
