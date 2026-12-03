//! What the workers and the execution wrapper read of the process they run
//! in, which its entry point built at startup.
use std::io::IsTerminal;

use crate::{
    client::connection::CommandPaths,
    env::{Environment, Launch},
    hosting::Place,
    places::Launcher,
    scoping::Scoping,
};

/// What the workers read of the process they run in: its paths, the
/// environment it inherited, its HTTP client, what its starter handed it
/// for its launch, whether it prints JSON, and the place a host opened for
/// it, when it runs in one.
#[derive(Clone, Copy)]
pub struct Caller<'a> {
    pub paths: &'a CommandPaths,
    pub env: &'a Environment,
    pub http: &'a shoal_http::LazyClient,
    pub launch: &'a Launch,
    pub json: bool,
    pub place: Option<&'a Place>,
}

impl Caller<'_> {
    /// Whether a user is on this process's terminal, on both stdin and
    /// stderr, whatever output it prints: where it starts work, beside this
    /// terminal or in it.
    pub fn on_terminal() -> bool {
        std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
    }

    /// Whether this process carries a scope that names its own workspace;
    /// a chat's scope names none.
    pub fn workspace_scoping(&self) -> Scoping {
        Scoping::of_workspace(self.env, crate::env::is_scoped())
    }

    /// What starts the work this process opens places for beside its
    /// terminal. A place a host opened for this process, or a terminal
    /// without a user, keeps work in place; a call that asked for JSON
    /// keeps its terminal's host.
    pub fn launcher(&self) -> Launcher {
        match self.place.is_none() && Self::on_terminal() {
            true => Launcher::Terminal,
            false => Launcher::Plain,
        }
    }
}

/// Whether the process that reaches the daemon through `paths`, or an
/// ancestor, carries a space's scope, so a child that cleared its scope
/// token is still bound by it.
pub fn inherits_scope(paths: &CommandPaths) -> bool {
    crate::process::scoped::inherits_scope(&paths.state, crate::env::is_scoped())
}

#[cfg(test)]
impl Caller<'static> {
    /// A caller with `paths` that inherited nothing and prints text.
    pub fn of(paths: &crate::paths::Paths) -> Self {
        Self {
            paths: Box::leak(Box::new(CommandPaths::from(paths.clone()))),
            env: Box::leak(Box::default()),
            http: Box::leak(Box::default()),
            launch: Box::leak(Box::default()),
            json: false,
            place: None,
        }
    }
}
