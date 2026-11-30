//! Telling other machines what became of a space whose threads they keep,
//! such as its comments on their reviews. See `docs/design/reviews.md`.
use futures_util::future::join_all;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
    protocol::{Operation, ThreadMethod},
    threads::CloseCause,
};

use crate::{Spaces, daemon::Daemon, events, model::Space, threads};
use anyhow::Result;
use shoal_protocol::events::EventKind;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Followed {
    /// It finished or went: its threads there close.
    Closed(CloseCause),
    /// That was undone: the threads it closed reopen.
    Reopened(CloseCause),
}

impl Followed {
    fn operation(self, id: &SpaceId) -> Operation {
        let opener = id.clone();
        Operation::Thread(match self {
            Self::Closed(cause) => ThreadMethod::CloseOpened { opener, cause },
            Self::Reopened(cause) => ThreadMethod::ReopenOpened { opener, cause },
        })
    }
}

impl Spaces {
    /// The hub holds the request for a machine that is offline, and this
    /// machine's outbox while the hub cannot be reached. A machine's refusal
    /// is only logged, since what happened here stands.
    pub async fn tell_other_machines(&self, daemon: &dyn Daemon, id: &SpaceId, followed: Followed) {
        let machines = daemon.machines().other_machines().await;
        let told = (machines.iter()).map(|machine| tell(daemon, machine, id, followed));
        join_all(told).await;
    }

    /// Skips a space that [wrote nothing elsewhere](Self::wrote_nothing_elsewhere).
    pub async fn tell_removed(&self, daemon: &dyn Daemon, space: &Space) {
        if self.wrote_nothing_elsewhere(space).await {
            return;
        }
        let closed = Followed::Closed(CloseCause::Removal);
        self.tell_other_machines(daemon, &space.id, closed).await;
    }

    /// Whether the space is disposable and no agent ever started in it, as a
    /// CI job's workspace: then it wrote no review and opened no thread on
    /// another machine. The journal keeps every agent start while the space
    /// is recorded; a failed read counts as a start.
    pub(crate) async fn wrote_nothing_elsewhere(&self, space: &Space) -> bool {
        if !space.disposable {
            return false;
        }
        let id = space.id.clone();
        let started = (self.store)
            .read(move |db| events::newest_of(db, &id, &[EventKind::AgentStarted]))
            .await;
        matches!(started, Ok(None))
    }

    /// Closes the threads the other machine's space opened here, and those
    /// it holds, telling their other openers. A removal also cancels its
    /// pending reviews here with their comments.
    pub async fn close_opened(
        &self,
        daemon: &dyn Daemon,
        opener: &SpaceId,
        cause: CloseCause,
    ) -> Result<()> {
        let (id, records) = (opener.clone(), self.records.clone());
        let (_, delivered) = (self.store)
            .write(move |tx| {
                if cause == CloseCause::Removal {
                    records.reviews().drop_pending_reviews(tx, &id)?;
                }
                threads::close(tx, records.coordination(), &id, cause)
            })
            .await?;
        let coordination = daemon.coordination();
        (coordination.announce_threads(daemon.coordination_daemon(), delivered)).await;
        Ok(())
    }
}

async fn tell(daemon: &dyn Daemon, machine: &Member, id: &SpaceId, followed: Followed) {
    let told = daemon.relay().tell_machine(machine, followed.operation(id));
    if let Err(error) = told.await {
        crate::log!(
            "machine {} did not follow {followed:?} of {id}: {error:#}",
            machine.name
        );
    }
}

#[cfg(test)]
mod tests;
