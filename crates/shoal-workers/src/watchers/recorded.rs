//! The daemon starts another watcher from the record once the watcher's process
//! is gone.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sessions::PlaceWatch;
use std::cell::{Cell, RefCell};

use crate::{
    client::connection::CommandPaths,
    process::identity,
    sessions::HostName,
    terminal::{Watched, place_environment},
};

pub(super) struct RecordedWatch {
    workspace: SpaceId,
    watch: RefCell<PlaceWatch>,
    taken: Cell<bool>,
}

impl RecordedWatch {
    /// `None` when this process cannot be identified.
    pub(super) fn new(
        (host, env): (HostName, &crate::env::Environment),
        server: String,
        place: &Watched,
        kept_at: Option<String>,
    ) -> Option<Self> {
        let watch = PlaceWatch {
            host,
            server,
            place: place.id.clone(),
            instance: place.instance.clone(),
            kept_at,
            env: place_environment(host, env),
            watcher: identity::capture(std::process::id()).ok().flatten()?,
        };
        Some(Self {
            workspace: place.workspace.clone(),
            watch: RefCell::new(watch),
            taken: Cell::new(false),
        })
    }

    /// Until the daemon takes the watch, a killed watcher's record names an
    /// older watch or none.
    pub(super) async fn record(&self, paths: &CommandPaths) {
        if self.taken.get() {
            return;
        }
        let watch = self.watch.borrow().clone();
        let sent = crate::client::places::watch_place(paths, &self.workspace, watch).await;
        self.taken.set(sent.is_ok());
    }

    /// Recorded so a watcher restarted in its place does not take the exemption
    /// up again.
    pub(super) async fn end_exemption(&self, paths: &CommandPaths) {
        self.watch.borrow_mut().kept_at = None;
        self.taken.set(false);
        self.record(paths).await;
    }

    /// A record left behind starts a watcher that finds its place as this one
    /// left it, and forgets it in turn.
    pub(super) async fn forget(self, paths: &CommandPaths) {
        let watch = self.watch.into_inner();
        let _ = crate::client::places::unwatch_place(paths, &self.workspace, watch).await;
    }
}

#[cfg(test)]
mod tests;
