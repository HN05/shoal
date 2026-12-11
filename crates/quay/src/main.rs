//! The `quay` command, which runs Quay's terminal client.
use std::process::ExitCode;

use clap::Parser;
use shoal_protocol::env::Environment;

/// Quay, Shoal's client, in the terminal. It shares Shoal's version.
#[derive(Debug, Parser)]
#[command(name = "quay", version)]
struct Quay {}

fn main() -> ExitCode {
    let Quay {} = Quay::parse();
    match quay_tui::run(&Environment::inherited()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("quay: {error:#}");
            ExitCode::FAILURE
        }
    }
}
