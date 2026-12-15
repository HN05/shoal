use std::{
    ops::Deref,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use shoal_protocol::{paths::Paths, scope_tokens::ScopeToken};
use tokio::net::UnixStream;

use super::{Daemon, Endpoint, unresponsive};

#[derive(Debug, Clone)]
pub struct Connector {
    pub paths: Paths,
    pub scope: Option<ScopeToken>,
}

impl Connector {
    /// The daemon of `SHOAL_STATE_DIR` in `env`, the environment the app
    /// inherited, else of the default state directory under its `HOME`.
    pub fn new(env: &shoal_protocol::env::Environment) -> Result<Self> {
        let state = env.var_os(shoal_protocol::env::STATE_DIR).map(Into::into);
        Ok(Self {
            paths: Paths::new(env, state)?,
            scope: None,
        })
    }

    pub fn scope(self, token: ScopeToken) -> Self {
        Self {
            scope: Some(token),
            ..self
        }
    }
}

impl Daemon for Connector {
    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint::Socket(&self.paths)
    }

    fn scope(&self) -> Option<ScopeToken> {
        self.scope.clone()
    }
}

#[derive(Debug, Clone)]
pub struct CommandPaths {
    listing: Option<shoal_protocol::hub::SelectedMachine>,
    paths: Paths,
    /// The scope of the space the process acts for, which it inherited or
    /// acts in; `None` for the user.
    scope: Option<ScopeToken>,
    /// The scope an approval of what the command does granted it, which
    /// requests carry in place of `scope`. Clones share it: a grant that a
    /// request deep in the command obtains, such as one to reach a space
    /// outside the scope, covers the command's later requests.
    granted: Arc<Mutex<Option<ScopeToken>>>,
}

impl CommandPaths {
    pub fn new(paths: Paths, scope: Option<ScopeToken>) -> Self {
        Self {
            paths,
            scope,
            listing: None,
            granted: Arc::default(),
        }
    }

    pub fn for_listing(mut self, machine: shoal_protocol::hub::SelectedMachine) -> Self {
        self.listing = Some(machine);
        self
    }

    pub fn listing_machine(&self) -> Option<&shoal_protocol::hub::SelectedMachine> {
        self.listing.as_ref()
    }

    pub fn is_scoped(&self) -> bool {
        self.scope.is_some()
    }

    /// Requests in the process's own scope, without the command's grant,
    /// which later grants to the command leave out too: an execution acts
    /// in its own right, and only the daemon that granted a scope token
    /// knows it.
    pub fn in_own_right(&self) -> Self {
        Self::new(self.paths.clone(), self.scope.clone())
    }

    /// Requests in the scope of `token`, that of the space whose agent the
    /// process runs, which no grant of the command so far covers.
    pub fn in_space_scope(&self, token: ScopeToken) -> Self {
        Self::new(self.paths.clone(), Some(token))
    }

    fn granted(&self) -> std::sync::MutexGuard<'_, Option<ScopeToken>> {
        (self.granted.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl From<CommandPaths> for Paths {
    fn from(paths: CommandPaths) -> Self {
        paths.paths
    }
}

impl Deref for CommandPaths {
    type Target = Paths;

    fn deref(&self) -> &Paths {
        &self.paths
    }
}

impl Daemon for CommandPaths {
    fn listing_on(&self) -> Option<shoal_protocol::hub::Location> {
        self.listing
            .as_ref()
            .map(|machine| machine.location.clone())
    }

    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint::Socket(&self.paths)
    }

    fn scope(&self) -> Option<ScopeToken> {
        (self.granted().clone()).or_else(|| self.scope.clone())
    }

    fn hold_grant(&self, token: ScopeToken) {
        *self.granted() = Some(token);
    }
}

pub(crate) async fn connect_socket(paths: &Paths) -> Result<UnixStream> {
    UnixStream::connect(&paths.socket).await.map_err(|error| {
        match unresponsive(Endpoint::Socket(paths)) {
            Some(unresponsive) => anyhow::Error::new(error).context(unresponsive),
            None => anyhow::Error::new(error).context(format!(
                "connect to {}; run `shoal daemon install` or `shoal daemon start`",
                paths.socket.display()
            )),
        }
    })
}
