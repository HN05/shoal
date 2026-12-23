//! The modules of the Python package `shoal` that run each pinned command
//! and read its output as typed values, generated from the commands'
//! arguments and output types. `docs/design/cli.md` says how it is used.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result};
use clap::CommandFactory;
use serde_json::Value;
use shoal_core::python::CommandModules;
use shoal_protocol::{hub::routing::Queued, written_schema};

use self::{blocks::Blocks, commands::Function, files::Outputs, py::Py, types::Types};
use crate::{
    cli::Cli,
    client::output::{acquisition::NotAcquired, error::CommandError},
};

mod blocks;
mod commands;
mod files;
mod py;
mod superseded;
#[cfg(test)]
mod tests;
mod types;

/// The id of an argument that, given any value, makes a command print what
/// it runs instead of its output.
pub(in crate::cli) type Passthrough = &'static str;

/// A pinned command: its path, the schema of what it prints, and whether it
/// prints that as a stream of lines.
pub(in crate::cli) struct Output {
    pub(in crate::cli) path: &'static [&'static str],
    pub(in crate::cli) schema: Value,
    pub(in crate::cli) lines: bool,
    pub(in crate::cli) passthrough: &'static [Passthrough],
}

/// The modules of the package that the repository holds, which the
/// generated modules call.
#[rustfmt::skip]
const WRITTEN: [(&str, &str); 3] = [
    ("_parse.py", include_str!("python_package/shoal/_parse.py")),
    ("_runtime.py", include_str!("python_package/shoal/_runtime.py")),
    ("_stream.py", include_str!("python_package/shoal/_stream.py")),
];

/// Each module of the package that runs commands, by its path below the
/// package: those generated from the commands and those they call.
pub(crate) fn modules() -> Result<CommandModules> {
    let mut modules = generated(super::leaf::outputs())?;
    modules.extend(WRITTEN.map(|(path, text)| (path.to_owned(), text.to_owned())));
    Ok(CommandModules::new(modules))
}

fn generated(outputs: Vec<Output>) -> Result<BTreeMap<String, String>> {
    let root = built_root();
    let globals = root_globals(&root);
    let commands = shown_commands(&root, outputs);
    let schemas = schemas(&commands);
    let blocks = Blocks::of(&schemas)?;
    let mut types = Types::new(&schemas, &blocks)?;
    let mut functions = Vec::new();
    let mut each = Vec::new();
    for (index, (output, command)) in commands.iter().enumerate() {
        let py = types.root(index)?;
        functions.push(function_of(output, command, &py, &globals, &types)?);
        each.push((output.path.join(" "), py, output.lines));
    }
    let (error, approval, held) = shared_outcomes(&mut types, commands.len())?;
    let outputs = Outputs {
        each,
        error,
        approval,
        held,
    };
    Ok(files::package(functions, types.render(), &outputs))
}

/// The command tree, with each subcommand built, as clap defers it until
/// its command is built.
fn built_root() -> clap::Command {
    let mut root = Cli::command();
    root.build();
    root
}

/// The ids of the root's global arguments, which every command takes and no
/// function does.
fn root_globals(root: &clap::Command) -> BTreeSet<String> {
    (root.get_arguments())
        .filter(|arg| arg.is_global_set())
        .map(|arg| arg.get_id().as_str().to_owned())
        .collect()
}

/// Each pinned command that is shown and no public method supersedes, with
/// its command in the tree.
fn shown_commands(root: &clap::Command, outputs: Vec<Output>) -> Vec<(Output, &clap::Command)> {
    (outputs.into_iter())
        .filter(|output| !superseded::superseded(output.path))
        .filter_map(|output| {
            let command = shown_command(root, output.path)?;
            Some((output, command))
        })
        .collect()
}

/// Each command's output schema, in their order, then those of the outcomes
/// every command shares, which [`shared_outcomes`] reads after them.
fn schemas(commands: &[(Output, &clap::Command)]) -> Vec<Value> {
    let each = commands.iter().map(|(output, _)| output.schema.clone());
    each.chain([
        written_schema::of::<CommandError>(),
        written_schema::of::<NotAcquired>(),
        written_schema::of::<Queued>(),
    ])
    .collect()
}

/// The types of the JSON error, an approval and a request the hub holds,
/// whose schemas follow the `commands` commands' own.
fn shared_outcomes(types: &mut Types<'_>, commands: usize) -> Result<(Py, Py, Py)> {
    Ok((
        types.root(commands)?,
        types.root(commands + 1)?,
        types.root(commands + 2)?,
    ))
}

/// The function of `output`'s command, at its path, returning `py`, or a
/// list of it for a command that prints lines.
fn function_of(
    output: &Output,
    command: &clap::Command,
    py: &Py,
    globals: &BTreeSet<String>,
    types: &Types<'_>,
) -> Result<(Vec<String>, Function)> {
    let returned = match output.lines {
        true => Py::List(Box::new(py.clone())),
        false => py.clone(),
    };
    let returns = (returned, output.passthrough);
    let mut function = Function::of(command, output.path, globals, returns)
        .with_context(|| format!("the function of `shoal {}`", output.path.join(" ")))?;
    if function.takes("follow") {
        let (listing, item) = match output.lines {
            true => (Py::List(Box::new(py.clone())), py.clone()),
            false => types.listing_and_item(py)?,
        };
        function.stream("follow", listing, item);
    } else if function.takes("live") {
        let (once, item) = types.once_and_live(py)?;
        function.stream("live", once, item);
    }
    let path = output.path.iter().map(ToString::to_string).collect();
    Ok((path, function))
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
