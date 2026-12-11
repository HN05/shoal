//! The `quay` command, which runs Quay's terminal client.
use std::process::ExitCode;

use clap::Parser;
use shoal_protocol::env::Environment;

/// libc's allocator keeps what it frees; `docs/design/distribution.md` says
/// why this one replaces it.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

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

#[cfg(all(test, target_env = "musl"))]
mod tests;
