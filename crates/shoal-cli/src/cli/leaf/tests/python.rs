//! The Python package `shoal`, which runs each pinned command and reads its
//! output as typed values, generated from the commands' arguments and output
//! types. `docs/design/cli.md` says how it is used.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, ensure};
use clap::CommandFactory;
use serde_json::Value;
use shoal_protocol::{hub::routing::Queued, test_support::pins::schema};

use self::{blocks::Blocks, commands::Function, files::Outputs, py::Py, types::Types};
use crate::{
    cli::Cli,
    client::output::{acquisition::NotAcquired, error::CommandError},
};

mod blocks;
mod commands;
mod files;
mod py;
mod types;

/// A pinned command: its path, the schema of what it prints, and whether it
/// prints that as a stream of lines.
pub(super) struct Output {
    pub(super) path: &'static [&'static str],
    pub(super) schema: Value,
    pub(super) lines: bool,
}

#[test]
fn the_python_package_is_what_the_pinned_commands_give() -> Result<()> {
    let outputs = super::outputs();
    files::check(&package_dir()?, &generated(outputs)?)
}

/// The package reads each command's samples, and its files parse as Python
/// 3.9.
#[test]
fn the_python_package_reads_every_sample() -> Result<()> {
    let tests = python_dir()?.join("tests");
    let ran = Command::new("python3")
        .arg("-B")
        .args(["-m", "unittest", "discover", "-s"])
        .arg(&tests)
        .args(["-p", "test_samples.py"])
        .output()
        .context("run python3")?;
    ensure!(
        ran.status.success(),
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    Ok(())
}

fn generated(outputs: Vec<Output>) -> Result<std::collections::BTreeMap<String, String>> {
    let mut root = Cli::command();
    // Subcommands are deferred until their command is built.
    root.build();
    let shared: BTreeSet<String> = (root.get_arguments())
        .map(|arg| arg.get_id().as_str().to_owned())
        .collect();
    let mut commands = Vec::new();
    for output in outputs {
        if let Some(command) = shown_command(&root, output.path) {
            commands.push((output, command));
        }
    }
    let mut schemas: Vec<Value> = commands
        .iter()
        .map(|(output, _)| output.schema.clone())
        .collect();
    schemas.extend([
        schema::<CommandError>(),
        schema::<NotAcquired>(),
        schema::<Queued>(),
    ]);
    let blocks = Blocks::of(&schemas)?;
    let mut types = Types::new(&schemas, &blocks)?;
    let mut functions = Vec::new();
    let mut each = Vec::new();
    for (index, (output, command)) in commands.iter().enumerate() {
        let py = types.root(index)?;
        let streamed = output.lines;
        let returned = match streamed {
            true => Py::List(Box::new(py.clone())),
            false => py.clone(),
        };
        let path: Vec<String> = output.path.iter().map(ToString::to_string).collect();
        let function = Function::of(command, output.path, &shared, returned)
            .with_context(|| format!("the function of `shoal {}`", path.join(" ")))?;
        each.push((path.join(" "), py, streamed));
        functions.push((path, function));
    }
    let shared = commands.len();
    let outputs = Outputs {
        each,
        error: types.root(shared)?,
        approval: types.root(shared + 1)?,
        held: types.root(shared + 2)?,
    };
    Ok(files::package(functions, types.render(), &outputs))
}

/// The command at `path`, unless it or a group above it is hidden.
fn shown_command<'a>(root: &'a clap::Command, path: &[&str]) -> Option<&'a clap::Command> {
    let mut command = root;
    for name in path {
        command = command.find_subcommand(name)?;
        if command.is_hide_set() {
            return None;
        }
    }
    Some(command)
}

fn python_dir() -> Result<PathBuf> {
    // Read at run time, as the pins are.
    let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    Ok(Path::new(&package).join("../shoal-core/src/python"))
}

fn package_dir() -> Result<PathBuf> {
    Ok(python_dir()?.join("shoal"))
}
