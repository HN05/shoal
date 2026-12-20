pub mod groups;
pub mod naming;
pub mod queued;

use crate::{
    config::Effective,
    env::Environment,
    terminal::{Configured, current},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launcher {
    /// A user is on the caller's terminal, and no host opened for the caller's
    /// process.
    Terminal,
    /// Keeps work in place: the caller runs in a place a host opened for it, or
    /// no user is on its terminal.
    Plain,
}

impl Launcher {
    pub fn host(self, settings: &Effective, env: &Environment) -> Configured {
        match self {
            Self::Terminal => current(settings, env),
            Self::Plain => Configured::plain(settings),
        }
    }
}
