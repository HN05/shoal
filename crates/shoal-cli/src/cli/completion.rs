//! Shell completion. It runs before the normal CLI: read-only, scoped and
//! time-bounded.
use clap::{Command, CommandFactory};
use clap_complete::env::{Elvish, Fish, Powershell, Shells};

use crate::env;
pub(in crate::cli) use positions::commands_taking;

mod bash;
mod candidates;
mod config_keys;
mod decorate;
mod positions;
mod settings;
mod typed;
mod values;
mod zsh;

pub fn command(env: env::Environment) -> Command {
    let mut command = crate::cli::Cli::command();
    let words: Vec<_> = std::env::args_os()
        .skip_while(|s| s != "--")
        .skip(1)
        .collect();
    let words = typed::up_to_cursor(words, &env);
    let typed = typed::Typed::of(&command, &words, env);
    // Decoration reads every command's arguments, which are deferred until built.
    command.build();
    decorate::decorate(command, &[], typed)
}

/// The shells completion registers for, each with clap's adapter but bash and
/// zsh, which quote what a condition holds.
pub const SHELLS: Shells<'static> = Shells(&[&bash::Bash, &Elvish, &Fish, &Powershell, &zsh::Zsh]);

#[cfg(test)]
mod tests;
