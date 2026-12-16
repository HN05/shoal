//! Telling other machines what became of a space whose threads they keep,
//! such as its comments on their reviews. See `docs/design/reviews.md`.
use futures_util::future::join_all;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        Member,
        notices::{NoticeId, ThreadChange},
    },
    protocol::{Operation, ThreadMethod},
    threads::CloseCause,
};

use crate::{
    Spaces,
    daemon::{Daemon, Records},
    events,
    follow_ups::{FollowUp, FollowUps},
    model::Space,
    threads,
};
use anyhow::Result;
use shoal_protocol::events::EventKind;
use shoal_store::{Write, space_records};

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
    pub(crate) async fn tell_other_machines(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        followed: Followed,
    ) {
        let machines = daemon.machines().other_machines().await;
        let told = (machines.iter()).map(|machine| tell(daemon, machine, id, followed));
        join_all(told).await;
    }

    /// Its removal tells them only where it may have
    /// [written elsewhere](Self::wrote_nothing_elsewhere).
    pub async fn tell_removed(&self, daemon: &dyn Daemon, space: &Space) {
        let closed = Followed::Closed(CloseCause::Removal);
        let told = FollowUps::call(FollowUp::TellOtherMachines(space.id.clone(), closed));
        if let Err(error) = self.follow_up(daemon, told).await {
            crate::log!("machines not told of {}'s removal: {error:#}", space.id);
        }
    }

    /// Whether the space is disposable and no agent ever started in it, as a
    /// CI job's workspace: then it wrote no review and opened no thread on
    /// another machine. A failed read counts as a start.
    pub(crate) async fn wrote_nothing_elsewhere(&self, space: &Space) -> bool {
        space.disposable && matches!(self.agent_started(&space.id).await, Ok(false))
    }

    /// Whether an agent ever started in the space: the journal keeps every
    /// start while the space is recorded, and the space's record those
    /// before its restore here.
    pub(crate) async fn agent_started(&self, id: &SpaceId) -> Result<bool> {
        let id = id.clone();
        (self.store)
            .read(move |db| {
                let recorded = space_records::of(db.state(), &id);
                Ok(recorded.is_some_and(|space| space.agent_started)
                    || events::newest_of(db, &id, &[EventKind::AgentStarted])?.is_some())
            })
            .await
    }

    pub async fn apply_thread_change(
        &self,
        daemon: &dyn Daemon,
        id: NoticeId,
        opener: SpaceId,
        change: ThreadChange,
    ) -> Result<()> {
        let records = self.records.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                if !records.notices().take_thread_change(tx, &opener, id.number) {
                    return Ok(FollowUps::default());
                }
                match change {
                    ThreadChange::Closed(cause) => close_opened(tx, &*records, &opener, cause),
                    ThreadChange::Reopened(cause) => {
                        let (_, reopening) =
                            threads::reopen(tx, records.coordination(), &opener, cause)?;
                        Ok(FollowUps::call(FollowUp::Coordination(reopening)))
                    }
                }
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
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
        let follow_ups = (self.store)
            .write(move |tx| close_opened(tx, &*records, &id, cause))
            .await?;
        self.follow_up(daemon, follow_ups).await
    }
}

/// Closing the threads tells their other openers.
fn close_opened(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
    cause: CloseCause,
) -> Result<FollowUps> {
    if cause == CloseCause::Removal {
        records.reviews().drop_pending_reviews(tx, opener)?;
    }
    let (_, closing) = threads::close(tx, records.coordination(), opener, cause)?;
    Ok(FollowUps::call(FollowUp::Coordination(closing)))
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
