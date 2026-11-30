//! What [`crate::Model::update`] asks a runtime or the shell to do. Each
//! result comes back as a [`crate::Msg`].
use shoal_protocol::subscriptions::records::Topic;

use crate::{
    replica::ReplicaBatch,
    settings::Settings,
    writes::{Write, WriteId},
};

#[derive(Debug, Clone)]
pub enum Effect {
    /// Work against Shoal, which a runtime runs.
    Daemon(DaemonEffect),
    /// Work of the platform, which the shell runs.
    Shell(ShellEffect),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonEffect {
    /// Subscribe to `topics`, reporting each update as `Msg::Records` and a
    /// lost connection as `Msg::SourceLost`, and subscribe again after a
    /// loss.
    Subscribe { topics: Vec<Topic> },
    /// Send `write`, answering with `Msg::WriteAccepted` or
    /// `Msg::WriteRefused`.
    Write { id: WriteId, write: Write },
}

#[derive(Debug, Clone)]
pub enum ShellEffect {
    /// Keep the settings for the next run.
    SaveSettings(Settings),
    /// Write the batch to the client's replica store, for a client without
    /// a daemon of its own.
    Store(Box<ReplicaBatch>),
}
