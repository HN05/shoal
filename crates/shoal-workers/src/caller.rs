use std::io::IsTerminal;

use crate::{
    client::connection::CommandPaths,
    env::{Environment, Launch},
    hosting::Place,
    places::Launcher,
    scoping::Scoping,
};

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
    /// On both stdin and stderr, whatever output it prints.
    pub fn on_terminal() -> bool {
        std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
    }

    /// A scope without a worktree names none.
    pub fn workspace_scoping(&self) -> Scoping {
        Scoping::of_workspace(self.env, self.paths.is_scoped())
    }

    /// A place a host opened for this process, or a terminal without a user,
    /// keeps work in place; a call that asked for JSON keeps its terminal's
    /// host.
    pub fn launcher(&self) -> Launcher {
        match self.place.is_none() && Self::on_terminal() {
            true => Launcher::Terminal,
            false => Launcher::Plain,
        }
    }
}

/// Checks ancestors too, so a child that cleared its scope token is still bound
/// by it.
pub fn inherits_scope(paths: &CommandPaths) -> bool {
    crate::process::scoped::inherits_scope(&paths.state, paths.is_scoped())
}

#[cfg(test)]
impl Caller<'static> {
    pub fn of(paths: &crate::paths::Paths) -> Self {
        Self {
            paths: Box::leak(Box::new(CommandPaths::new(paths.clone(), None))),
            env: Box::leak(Box::default()),
            http: Box::leak(Box::default()),
            launch: Box::leak(Box::default()),
            json: false,
            place: None,
        }
    }
}
