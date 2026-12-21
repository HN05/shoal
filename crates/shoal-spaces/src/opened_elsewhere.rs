use futures_util::future::join_all;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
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
    Closed(CloseCause),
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
    /// A machine's refusal is only logged, since what happened here stands.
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

    pub async fn tell_removed(&self, daemon: &dyn Daemon, space: &Space) {
        let closed = Followed::Closed(CloseCause::Removal);
        let told = FollowUps::call(FollowUp::TellOtherMachines(space.id.clone(), closed));
        if let Err(error) = self.follow_up(daemon, told).await {
            crate::log!("machines not told of {}'s removal: {error:#}", space.id);
        }
    }

    /// A disposable space where no agent ever started, as a CI job's workspace,
    /// wrote no review and opened no thread on another machine. A failed read
    /// counts as a start.
    pub(crate) async fn wrote_nothing_elsewhere(&self, space: &Space) -> bool {
        space.disposable && matches!(self.agent_started(&space.id).await, Ok(false))
    }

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
