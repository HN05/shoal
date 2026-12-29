//! The service that runs Shoal's few privileged operations on Linux as root.
//! It treats every caller as compromised, the user's daemon included.
//! `docs/design/privileged.md` describes its trust boundary and lifecycle.
#![cfg(target_os = "linux")]

mod activation;
mod callers;
mod installed;
mod ledger;
pub mod operations;
mod policy;
mod runs;
mod service;
mod trusted_files;

use std::{ffi::OsString, io::Write as _, path::Path, process::ExitCode, time::Duration};

use anyhow::{Result, bail};
use shoal_privileged_protocol::{VERSION, installation};

use crate::{installed::Installed, runs::Runs, service::Service, trusted_files::Owner};

/// How long the service outlives its last request, unless it protects
/// something.
const IDLE: Duration = Duration::from_secs(60);

pub fn run(arguments: impl Iterator<Item = OsString>) -> ExitCode {
    match start(&arguments.collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("shoal-privileged: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// The service takes no path or setting from its caller's side, so none can
/// be pointed elsewhere.
fn start(arguments: &[OsString]) -> Result<()> {
    match arguments {
        [] => serve(),
        [version] if version == "--version" => {
            writeln!(std::io::stdout(), "shoal-privileged {VERSION}")?;
            Ok(())
        }
        _ => bail!("the only argument is --version"),
    }
}

fn serve() -> Result<()> {
    abort_on_panic();
    let listener = activation::listener()?;
    let policy = Path::new(installation::POLICY);
    let runs = Runs::open(
        Installed,
        policy,
        Path::new(installation::STATE),
        Owner::ROOT,
    )?;
    Service::new(runs).serve(&listener, IDLE)
}

/// End the whole process, so that systemd restarts it and it recovers from
/// its ledgers, rather than serve on without the thread that panicked.
fn abort_on_panic() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        std::process::abort();
    }));
}

#[cfg(test)]
mod specs;
#[cfg(test)]
mod stand_in;
