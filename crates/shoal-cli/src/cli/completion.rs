//! Shell completion. It runs before the normal CLI: read-only, scoped and
//! time-bounded.
use clap::{Command, CommandFactory};

use crate::env;

mod candidates;
mod decorate;
mod settings;
mod typed;
mod values;

/// The command line to complete, for the process that inherited `env`.
pub fn command(env: env::Environment) -> Command {
    let mut command = crate::cli::Cli::command();
    let words: Vec<_> = std::env::args_os()
        .skip_while(|s| s != "--")
        .skip(1)
        .collect();
    let typed = typed::Typed::of(&command, &words, env);
    // Decoration reads every command's arguments, which are deferred until built.
    command.build();
    decorate::decorate(command, &[], typed)
}

#[cfg(test)]
mod tests;
