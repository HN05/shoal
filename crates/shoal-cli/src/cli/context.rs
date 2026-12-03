//! Per-invocation CLI settings shared by every command handler.
use std::io::{self, IsTerminal};

use crate::client::output::{self, Output, acquisition::NotAcquired};
use anyhow::Result;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::hub::routing::Queued;
use shoal_workers::caller::Caller;

use crate::{
    cli::output::{Palette, Style},
    client::connection::CommandPaths,
    env::{Environment, Launch},
    paths::Paths,
    scoping::Scoping,
};

mod typed;

pub(in crate::cli) use typed::{CommandContext, json_line};

pub struct Context {
    pub paths: CommandPaths,
    /// The environment the process read at startup.
    pub env: Environment,
    /// The process's HTTP client, through the proxies `env` names.
    pub http: shoal_http::LazyClient,
    /// What the process that started this one handed it for its launch.
    pub launch: Launch,
    /// The place a backend opened for this process, when it runs in one.
    pub(in crate::cli) place: Option<shoal_workers::hosting::Place>,
    /// Emit machine-readable output and never prompt.
    pub json: bool,
    pub(in crate::cli) recent: Option<String>,
    /// What the command sends for the space it acts on, as its declaration
    /// says, by which a picker its handler did not build judges spaces.
    pub(in crate::cli) acting: Option<std::sync::Arc<crate::cli::ui::Acting>>,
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

    pub fn new(paths: Paths, env: Environment, json: bool) -> Self {
        let proxies = shoal_http::Proxies::from_variables(|name| env.var(name).map(Into::into));
        Self {
            paths: CommandPaths::new(paths, crate::env::inherited_scope(&env)),
            launch: Launch::handed(&env),
            http: shoal_http::LazyClient::new(proxies),
            env,
            json,
            place: None,
            recent: None,
            acting: None,
            command: Vec::new(),
        }
    }

    /// Whether this process, or an ancestor, carries a space's scope, so a
    /// child that cleared its scope token is still bound by it.
    pub fn inherits_scope(&self) -> bool {
        shoal_workers::caller::inherits_scope(&self.paths)
    }

    /// Whether this process acts for a space, as [`Self::inherits_scope`]
    /// says.
    pub fn scoping(&self) -> Scoping {
        Scoping::inherited(&self.paths.state, self.paths.is_scoped())
    }

    /// Whether this process carries a scope that names its own workspace;
    /// a chat's scope names none.
    pub fn workspace_scoping(&self) -> Scoping {
        Scoping::of_workspace(&self.env, self.paths.is_scoped())
    }

    /// This context for a launch that takes the slot of the queue entry
    /// `entry`.
    pub(in crate::cli) fn in_slot_of(self, entry: QueueEntryId) -> Self {
        Self {
            launch: self.launch.in_slot_of(entry),
            ..self
        }
    }

    /// A context that reports as this one does, for what follows once the
    /// command has taken this one.
    pub(in crate::cli) fn reporting(&self) -> Self {
        Self {
            paths: self.paths.clone(),
            env: self.env.clone(),
            http: self.http.clone(),
            launch: self.launch.clone(),
            json: self.json,
            place: None,
            recent: None,
            acting: None,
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

    pub fn caller(&self) -> Caller<'_> {
        Caller {
            paths: &self.paths,
            env: &self.env,
            http: &self.http,
            launch: &self.launch,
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
