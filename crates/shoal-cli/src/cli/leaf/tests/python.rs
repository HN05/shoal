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
use serde_json::{Value, json};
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

/// An argument that makes a command print what it runs or fetches instead
/// of its output: given any value, or the value it names.
pub(super) type Passthrough = (&'static str, Option<&'static str>);

/// A pinned command: its path, the schema of what it prints, and whether it
/// prints that as a stream of lines.
pub(super) struct Output {
    pub(super) path: &'static [&'static str],
    pub(super) schema: Value,
    pub(super) lines: bool,
    pub(super) passthrough: &'static [Passthrough],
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
    let mut command = Command::new("python3");
    command.args(["-B", "-m", "unittest", "discover", "-s"]);
    command.arg(&tests).args(["-p", "test_samples.py"]);
    shoal_subprocess::checked_output("python3", command.output())?;
    Ok(())
}

/// A call and what the CLI's own parser reads from the command line it
/// runs: each argument's values by its id, and the arguments it leaves out.
struct Call {
    call: Value,
    given: &'static [(&'static str, &'static [&'static str])],
    absent: &'static [&'static str],
}

/// The positional arguments of each layout reach the arguments the call
/// names: after `--`, before a command's trailing values, and where a
/// missing one comes first.
#[test]
fn each_call_runs_the_arguments_it_names() -> Result<()> {
    let calls = [
        Call {
            call: json!(["run", ["test"], {}]),
            given: &[("name", &["test"])],
            absent: &["args"],
        },
        Call {
            call: json!(["run", ["test"], {"args": ["-p", "api"]}]),
            given: &[("name", &["test"]), ("args", &["-p", "api"])],
            absent: &[],
        },
        Call {
            call: json!(["run", [], {"args": ["ls", "-l"]}]),
            given: &[("args", &["ls", "-l"])],
            absent: &["name"],
        },
        Call {
            call: json!(["start", ["shoal"], {}]),
            given: &[("repository", &["shoal"])],
            absent: &["args"],
        },
        Call {
            call: json!(["start", ["shoal"], {"machine": true}]),
            given: &[("repository", &["shoal"]), ("machine", &[""])],
            absent: &[],
        },
        Call {
            call: json!(["branch.rename", ["next"], {}]),
            given: &[("branch", &["next"])],
            absent: &["workspace"],
        },
        Call {
            call: json!(["branch.rename", ["next"], {"workspace": 3}]),
            given: &[("workspace", &["3"]), ("branch", &["next"])],
            absent: &[],
        },
        Call {
            call: json!(["issue.ls", ["two", "-words"], {}]),
            given: &[("query", &["two", "-words"])],
            absent: &[],
        },
        Call {
            call: json!(["update", [], {"version": "0.40.2"}]),
            given: &[("version", &["0.40.2"])],
            absent: &[],
        },
        Call {
            call: json!(["view", ["ci2765"], {}]),
            given: &[("item", &["ci2765"])],
            absent: &[],
        },
    ];
    let requested: Vec<&Value> = calls.iter().map(|call| &call.call).collect();
    let helper = python_dir()?.join("tests/argv.py");
    let mut command = Command::new("python3");
    command
        .arg("-B")
        .arg(&helper)
        .arg(serde_json::to_string(&requested)?);
    let printed = shoal_subprocess::checked_output("python3", command.output())?;
    let lines: Vec<Vec<String>> = serde_json::from_str(&printed)?;
    for (call, argv) in calls.iter().zip(lines) {
        check_parsed(call, &argv).with_context(|| format!("{} runs {argv:?}", call.call))?;
    }
    Ok(())
}

fn check_parsed(call: &Call, argv: &[String]) -> Result<()> {
    let mut matches = &Cli::command()
        .try_get_matches_from(std::iter::once("shoal").chain(argv.iter().map(String::as_str)))?;
    while let Some((_, sub)) = matches.subcommand() {
        matches = sub;
    }
    for (id, expected) in call.given {
        let values: Vec<String> = (matches.get_raw(id).into_iter().flatten())
            .map(|value| value.to_string_lossy().into_owned())
            .collect();
        ensure!(
            values == *expected,
            "{id} reads as {values:?}, not {expected:?}"
        );
    }
    for id in call.absent {
        ensure!(matches.get_raw(id).is_none(), "{id} reads a value");
    }
    Ok(())
}

fn generated(outputs: Vec<Output>) -> Result<std::collections::BTreeMap<String, String>> {
    let mut root = Cli::command();
    // Subcommands are deferred until their command is built.
    root.build();
    let globals: BTreeSet<String> = (root.get_arguments())
        .filter(|arg| arg.is_global_set())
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
        let returns = (returned, output.passthrough);
        let function = Function::of(command, output.path, &globals, returns)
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
