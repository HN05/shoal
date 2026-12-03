//! The places Shoal opens for work the daemon queued or a command starts
//! beside its caller.
pub mod groups;
pub mod naming;
pub mod queued;

use crate::{
    config::Effective,
    env::Environment,
    terminal::{Configured, current},
};

/// What starts the work a command opens places for beside its caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launcher {
    /// The host serving the caller's terminal, which a user is on and no
    /// host opened for the caller's process.
    Terminal,
    /// A plain host, which keeps work in place: the caller runs in a place
    /// a host opened for it, or no user is on its terminal.
    Plain,
}

impl Launcher {
    /// The host that starts work beside the caller, a process that
    /// inherited `env`, under `settings`.
    pub fn host(self, settings: &Effective, env: &Environment) -> Configured {
        match self {
            Self::Terminal => current(settings, env),
            Self::Plain => Configured::plain(settings),
        }
    }
}
