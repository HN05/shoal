//! Quay's native runtime: it runs the core's daemon effects with tokio and
//! `shoal-client` against the local daemon, reporting each result as a
//! message.
mod agents;
mod app;
mod forwarding;
mod reading;
mod removing;
mod sessions;
mod starting;
mod subscribing;
mod writing;

use quay_core::{
    Msg,
    effects::{DaemonEffect, Effect, ShellEffect},
    writes::{Write, WriteId},
};
use shoal_client::connection::Connector;
use std::{collections::BTreeMap, ffi::OsString};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use tokio::{sync::mpsc, task::AbortHandle};

pub use app::App;

pub struct Runtime {
    connector: Connector,
    /// Where the shell's process finds programs, which the daemon looks
    /// for agents on.
    search_path: OsString,
    messages: mpsc::UnboundedSender<Msg>,
    subscription: Option<AbortHandle>,
    // One task sends the writes in order, so a later write never lands
    // before an earlier one, such as two renames of a space.
    writes: mpsc::UnboundedSender<(WriteId, Write)>,
    writer: AbortHandle,
    forwards: BTreeMap<(SpaceId, String), AbortHandle>,
    open_items: BTreeMap<RepositoryId, AbortHandle>,
    session: Option<AbortHandle>,
}

impl Runtime {
    pub fn new(
        connector: Connector,
        search_path: OsString,
    ) -> (Self, mpsc::UnboundedReceiver<Msg>) {
        let (messages, received) = mpsc::unbounded_channel();
        let (writes, queued) = mpsc::unbounded_channel();
        let writer = tokio::spawn(writing::send_in_order(
            connector.clone(),
            queued,
            messages.clone(),
        ));
        let runtime = Self {
            connector,
            search_path,
            messages,
            subscription: None,
            writes,
            writer: writer.abort_handle(),
            forwards: BTreeMap::new(),
            open_items: BTreeMap::new(),
            session: None,
        };
        (runtime, received)
    }

    pub fn run(&mut self, effect: Effect) -> Option<ShellEffect> {
        match effect {
            Effect::Daemon(effect) => {
                self.run_daemon(effect);
                None
            }
            Effect::Shell(effect) => Some(effect),
        }
    }

    fn run_daemon(&mut self, effect: DaemonEffect) {
        let connector = self.connector.clone();
        let messages = self.messages.clone();
        match effect {
            DaemonEffect::Subscribe { topics } => {
                let followed = subscribing::Followed::Topics(topics);
                let task = tokio::spawn(subscribing::follow(connector, followed, messages));
                if let Some(previous) = self.subscription.replace(task.abort_handle()) {
                    previous.abort();
                }
            }
            DaemonEffect::FollowOpenItems { repository } => {
                let followed = subscribing::Followed::OpenItems(repository.clone());
                let task = tokio::spawn(subscribing::follow(connector, followed, messages));
                if let Some(previous) = self.open_items.insert(repository, task.abort_handle()) {
                    previous.abort();
                }
            }
            DaemonEffect::StopOpenItems { repository } => {
                if let Some(following) = self.open_items.remove(&repository) {
                    following.abort();
                }
            }
            DaemonEffect::Write { id, write } => {
                // The writer runs as long as the runtime does.
                let _ = self.writes.send((id, write));
            }
            DaemonEffect::ReadStartChoices { repository } => {
                let search_path = self.search_path.clone();
                tokio::spawn(async move {
                    let read = starting::choices(&connector, &repository, &search_path).await;
                    // A draft starts without the choices, so a failed read
                    // only takes back the ones read before.
                    let _ = messages.send(match read {
                        Ok(choices) => Msg::StartChoicesRead {
                            repository,
                            choices,
                        },
                        Err(_) => Msg::StartChoicesLost { repository },
                    });
                });
            }
            DaemonEffect::CheckRemoval { space } => {
                tokio::spawn(async move {
                    let checked = removing::check(&connector, &space).await;
                    let _ = messages.send(Msg::RemovalChecked {
                        space,
                        result: checked.map(Box::new).map_err(|error| reason(&error)),
                    });
                });
            }
            DaemonEffect::LoadDiff { space, load } => {
                tokio::spawn(async move {
                    let result = reading::diff(&connector, &space).await;
                    let _ = messages.send(Msg::DiffLoaded {
                        space,
                        load,
                        result,
                    });
                });
            }
            DaemonEffect::LoadFiles { space, load } => {
                tokio::spawn(async move {
                    let result = reading::files(&connector, &space).await;
                    let _ = messages.send(Msg::FilesLoaded {
                        space,
                        load,
                        result,
                    });
                });
            }
            DaemonEffect::LoadDemos { space, load } => {
                tokio::spawn(async move {
                    let result = reading::demos(&connector, &space).await;
                    let _ = messages.send(Msg::DemosLoaded {
                        space,
                        load,
                        result,
                    });
                });
            }
            DaemonEffect::ForwardDemo { space, name } => {
                let forwarding = forwarding::run(connector, space.clone(), name.clone(), messages);
                let task = tokio::spawn(forwarding).abort_handle();
                if let Some(previous) = self.forwards.insert((space, name), task) {
                    previous.abort();
                }
            }
            DaemonEffect::StopForward { space, name } => {
                if let Some(forward) = self.forwards.remove(&(space, name)) {
                    forward.abort();
                }
            }
            DaemonEffect::FollowSession { space } => {
                let task = tokio::spawn(sessions::follow(connector, space, messages));
                if let Some(previous) = self.session.replace(task.abort_handle()) {
                    previous.abort();
                }
            }
            DaemonEffect::StopSession => {
                if let Some(follow) = self.session.take() {
                    follow.abort();
                }
            }
            DaemonEffect::ReadSessionPage { space, read } => {
                tokio::spawn(async move {
                    let file = read.file.clone();
                    let result = sessions::page(&connector, &space, read).await;
                    let _ = messages.send(Msg::SessionPageRead {
                        space,
                        file,
                        result,
                    });
                });
            }
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(subscription) = self.subscription.take() {
            subscription.abort();
        }
        self.writer.abort();
        for forward in self.forwards.values() {
            forward.abort();
        }
        for following in self.open_items.values() {
            following.abort();
        }
        if let Some(follow) = self.session.take() {
            follow.abort();
        }
    }
}

fn reason(error: &anyhow::Error) -> String {
    format!("{error:#}")
}

#[cfg(test)]
mod tests;
