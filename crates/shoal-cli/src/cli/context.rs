//! Per-invocation CLI settings shared by every command handler.
use std::io::{self, IsTerminal};

use crate::client::output::{self, Output, acquisition::NotAcquired};
use anyhow::Result;
use shoal_protocol::hub::routing::Queued;
use shoal_workers::hosting::Caller;

use crate::{
    cli::output::{Palette, Style},
    client::connection::CommandPaths,
    paths::Paths,
};

mod typed;

pub(in crate::cli) use typed::{CommandContext, json_line};

pub struct Context {
    pub paths: CommandPaths,
    /// The place a backend opened for this process, when it runs in one.
    pub(in crate::cli) place: Option<shoal_workers::hosting::Place>,
    /// Emit machine-readable output and never prompt.
    pub json: bool,
    pub(in crate::cli) recent: Option<String>,
    /// The subcommand path, such as `["repo", "rm"]`, whose arguments
    /// refusals name.
    pub(in crate::cli) command: Vec<String>,
}

impl Context {
    pub async fn progress<T>(
        &self,
        message: &str,
        work: impl std::future::Future<Output = T>,
    ) -> T {
        crate::cli::progress::run(self.json, message, work).await
    }

    /// Classify pasted links of the forge hosts the global config pins as
    /// their forges, reading the config only once a forge link is parsed. A
    /// config that does not load reports itself to the command that reads it.
    pub fn learn_pinned_forges(&self) {
        let paths = self.paths.clone();
        crate::forge::hosts::learn_pins(move || {
            crate::config::Config::load(&paths)
                .map(|config| config.machine.forges.pins())
                .unwrap_or_default()
        });
    }

    pub fn new(paths: Paths, json: bool) -> Self {
        Self {
            paths: paths.into(),
            json,
            place: None,
            recent: None,
            command: Vec::new(),
        }
    }

    /// A context that reports as this one does, for what follows once the
    /// command has taken this one.
    pub(in crate::cli) fn reporting(&self) -> Self {
        Self {
            paths: self.paths.clone(),
            json: self.json,
            place: None,
            recent: None,
            command: self.command.clone(),
        }
    }

    /// Prompts are allowed: a human is on both stdin and stderr, and the caller
    /// did not ask for JSON. It decides only whether to ask or pick; what the
    /// command does follows [`Self::on_terminal`], since JSON changes only
    /// the output.
    pub fn interactive(&self) -> bool {
        Self::is_interactive(self.json)
    }

    /// Inspect-and-act flows require their displayed details to be visible too.
    pub fn interactive_output(&self) -> bool {
        self.interactive() && io::stdout().is_terminal()
    }

    /// A human is on both stdin and stderr, whatever output the caller asked
    /// for: where the command starts work, such as beside this terminal or
    /// in it.
    pub fn on_terminal(&self) -> bool {
        Self::is_interactive(false)
    }

    pub(in crate::cli) fn caller(&self) -> Caller<'_> {
        Caller {
            paths: &self.paths,
            json: self.json,
            place: self.place.as_ref(),
        }
    }

    pub fn is_interactive(json: bool) -> bool {
        !json && io::stdin().is_terminal() && io::stderr().is_terminal()
    }

    /// Print that the command waits for an approval, or was denied one,
    /// which every command prints the same way in place of its output.
    pub(in crate::cli) fn approval(&self, message: &str, outcome: NotAcquired) -> Result<()> {
        self.outcome(message, &outcome)
    }

    /// Print that the hub holds the command's request for an offline
    /// machine, which every command prints the same way in place of its
    /// output.
    pub(in crate::cli) fn held(&self, message: &str, queued: &Queued) -> Result<()> {
        self.outcome(message, queued)
    }

    /// One pin each holds these outcomes, apart from any command's
    /// declaration, so no command's context prints them.
    fn outcome(&self, message: &str, value: &impl Output) -> Result<()> {
        match self.json {
            true => outln!("{}", output::json(value)?),
            false => outln!("{}", Palette::stdout(false).paint(Style::Warning, message)),
        }
        Ok(())
    }
}

/// `" (detail)"`-style suffix for an optional field, empty when absent.
pub fn optional(value: Option<&str>, format: impl FnOnce(&str) -> String) -> String {
    value.map(format).unwrap_or_default()
}
