//! `shoal run generate` writes the OpenRPC document from the checked-out
//! source and sums up which daemon requests the public API covers;
//! `-- --coverage` lists the requests by coverage.
use std::{
    env,
    fmt::Display,
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
};

use shoal_bindings::{Error, python};
use shoal_rpc::openrpc::COMMITTED_PATH;

mod coverage;

const USAGE: &str = "usage: shoal-generate [--coverage]";

enum Mode {
    Write,
    Coverage,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let mode = match arguments.as_slice() {
        [] => Mode::Write,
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

/// The OpenRPC document's text, from the checked-out source. The bindings
/// that shoal-core's build script renders from it must render, so that a
/// document the renderer refuses never reaches a build.
fn document() -> Result<String, Error> {
    let text = shoal_rpc::openrpc::text();
    let model = shoal_bindings::model(&text)?;
    shoal_bindings::lua_modules(&model)?;
    python::files(&model)?;
    Ok(text)
}

fn write(root: &Path) -> Result<ExitCode, String> {
    let text = document().map_err(|error| error.to_string())?;
    let path = root.join(COMMITTED_PATH);
    if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
        fs::write(&path, &text)
            .map_err(|error| format!("cannot write {COMMITTED_PATH}: {error}"))?;
        say(format_args!("updated {COMMITTED_PATH}"))?;
    }
    say(coverage::summary(&requests()))?;
    Ok(ExitCode::SUCCESS)
}
