//! `shoal run generate` writes the generated files from the checked-out
//! source and sums up which daemon requests the public API covers;
//! `-- --check` reports how the working tree differs from those files, and
//! `-- --coverage` lists the requests by coverage.
use std::{
    env,
    fmt::Display,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
};

use shoal_bindings::{coverage, files};

const USAGE: &str = "usage: shoal-bindings [--check | --coverage]";

enum Mode {
    Write,
    Check,
    Coverage,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let mode = match arguments.as_slice() {
        [] => Mode::Write,
        [flag] if flag == "--check" => Mode::Check,
        [flag] if flag == "--coverage" => Mode::Coverage,
        _ => return fail(USAGE),
    };
    let root = match env::current_dir().map(|directory| repository_root(&directory)) {
        Ok(Some(root)) => root,
        Ok(None) => return fail("run this inside Shoal's repository"),
        Err(error) => return fail(&format!("cannot read the current directory: {error}")),
    };
    let result = match mode {
        Mode::Write => write(&root),
        Mode::Check => check(&root),
        Mode::Coverage => {
            say(coverage::listing(&requests()).trim_end()).map(|()| ExitCode::SUCCESS)
        }
    };
    result.unwrap_or_else(|message| fail(&message))
}

/// Print `text` and a newline, failing once stdout's reader has gone.
fn say(text: impl Display) -> Result<(), String> {
    writeln!(io::stdout(), "{text}").map_err(|error| format!("cannot print: {error}"))
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::FAILURE
}

/// The nearest directory at or above `directory` that holds Shoal's
/// workspace manifest and the public API's crate.
fn repository_root(directory: &Path) -> Option<PathBuf> {
    (directory.ancestors())
        .find(|candidate| candidate.join("crates/shoal-rpc/Cargo.toml").is_file())
        .map(Path::to_path_buf)
}

fn requests() -> Vec<shoal_rpc::coverage::Request> {
    shoal_rpc::coverage::requests().collect()
}

fn write(root: &Path) -> Result<ExitCode, String> {
    let generated = shoal_bindings::generate().map_err(|error| error.to_string())?;
    let differences = files::compare(root, &generated).map_err(|error| error.to_string())?;
    files::apply(root, &generated, &differences).map_err(|error| error.to_string())?;
    for difference in &differences {
        say(format_args!("updated {}", difference.path().display()))?;
    }
    say(coverage::summary(&requests()))?;
    Ok(ExitCode::SUCCESS)
}
fn check(root: &Path) -> Result<ExitCode, String> {
    let generated = shoal_bindings::generate().map_err(|error| error.to_string())?;
    let again = shoal_bindings::generate().map_err(|error| error.to_string())?;
    let nondeterministic = generated.nondeterministic(&again);
    if !nondeterministic.is_empty() {
        let paths: Vec<String> = (nondeterministic.iter())
            .map(|path| path.display().to_string())
            .collect();
        let paths = paths.join(", ");
        return Err(format!("a second generation wrote other bytes to {paths}"));
    }
    let differences = files::compare(root, &generated).map_err(|error| error.to_string())?;
    if differences.is_empty() {
        say("The generated files are current.")?;
        return Ok(ExitCode::SUCCESS);
    }
    say(files::report(&generated, &differences).trim_end())?;
    Ok(ExitCode::FAILURE)
}
