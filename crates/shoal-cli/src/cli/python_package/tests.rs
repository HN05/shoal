use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, ensure};
use clap::CommandFactory;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::superseded::SUPERSEDED;
use crate::cli::Cli;

/// A state directory where the package is installed as the daemon installs
/// it, with the modules this build generates.
fn installed() -> Result<TempDir> {
    let state = tempfile::tempdir()?;
    shoal_core::python::install(state.path(), &super::modules()?)?;
    Ok(state)
}

/// Python, importing the package installed below `state`.
fn python(state: &Path) -> Command {
    let mut command = Command::new("python3");
    command.arg("-B").env(
        shoal_core::python::SEARCH_PATH,
        shoal_core::python::directory(state),
    );
    command
}

/// The package's Python tests, found at run time, as CI moves the built
/// tests.
fn tests_dir() -> Result<PathBuf> {
    let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    Ok(Path::new(&package).join("src/cli/python_package/tests"))
}

/// The installed package passes its Python tests: it reads each command's
/// samples, its files parse as Python 3.9, and its runtime runs commands.
#[test]
fn the_installed_package_passes_its_python_tests() -> Result<()> {
    let state = installed()?;
    let mut command = python(state.path());
    command
        .args(["-m", "unittest", "discover", "-s"])
        .arg(tests_dir()?);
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
            call: json!(["log", ["s3"], {"follow": true}]),
            given: &[("space", &["s3"]), ("follow", &["true"])],
            absent: &[],
        },
        Call {
            call: json!(["alert.list", [], {"follow": true, "keep_unread": true}]),
            given: &[("follow", &["true"]), ("keep_unread", &["true"])],
            absent: &[],
        },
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
            call: json!(["config.set", ["agents.default=stub", "-old=1"], {}]),
            given: &[("assignments", &["agents.default=stub", "-old=1"])],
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
    let state = installed()?;
    let mut command = python(state.path());
    command
        .arg(tests_dir()?.join("argv.py"))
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

#[test]
fn each_superseded_command_is_pinned_and_its_methods_are_public() -> Result<()> {
    let pinned: BTreeSet<&[&str]> = (crate::cli::leaf::outputs().into_iter())
        .map(|output| output.path)
        .collect();
    let document: Value = serde_json::from_str(&shoal_rpc::openrpc::text())?;
    let methods: BTreeSet<&str> = (document["methods"].as_array().into_iter().flatten())
        .filter_map(|method| method["name"].as_str())
        .collect();
    for (path, replacements) in SUPERSEDED {
        ensure!(
            pinned.contains(path),
            "`shoal {}` is no pinned command",
            path.join(" ")
        );
        for method in *replacements {
            ensure!(methods.contains(method), "{method} is no public method");
        }
    }
    Ok(())
}
