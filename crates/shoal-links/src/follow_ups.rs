//! What follows a committed change of the links' records, as values the
//! change's writer returns and [`Links::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use futures_util::future::BoxFuture;
use shoal_daemon_base::log;
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::links::issue::Worker;

use crate::{
    Links,
    daemon::Daemon,
    head_statuses::PolledHead,
    issue::Sharing,
    wait::{conflict_cancels::Conflict, pr_ends::PrEnded},
};

/// The follow-ups of one or more changes, run in the order they were added,
/// then the wakes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    calls: Vec<FollowUp>,
}

/// A call into another subsystem, or into the links' own memory, that a
/// change causes.
#[derive(Debug, PartialEq)]
pub enum FollowUp {
    /// Sync the repository's default branch, which a merge moved and other
    /// workspaces' conflict checks read.
    SyncRepository(RepositoryId),
    /// Publish the space's progress to its PRs, whose draft state it
    /// follows.
    PublishProgress(SpaceId),
    /// Settle the agent account on the space's issues again.
    SettleAgents(SpaceId),
    /// Cancel the CI at the heads of the space's PRs that newly conflict.
    CancelConflictingRuns(SpaceId, Vec<Conflict>),
    /// Start the watches of the items the space just linked, for a caller
    /// that holds its item claim until the follow-ups ran.
    StartWatches(SpaceId, Vec<ItemRef>),
    DeliverAssignment(SpaceId, ItemRef),
    /// Tell both sides that the space now works an issue others work.
    TellOverlaps(Overlap),
    /// Tell the coordinator of a space with an agent of its own that one
    /// of its assigned PRs ended.
    TellPrEnded(PrEnded),
    /// Post the statuses the heads of the space's open PRs lack.
    PostHeadStatuses(SpaceId, Vec<PolledHead>),
    /// Sync the reviews of the PRs of these heads, which the space
    /// follows, with their forge threads, in the workspace whose reviews
    /// each PR's are.
    SyncReviews(SpaceId, Vec<PolledHead>),
}

/// A space that came to work the issue `url`, as `sharing` says, which
/// `others` work too.
#[derive(Debug, PartialEq)]
pub struct Overlap {
    pub id: SpaceId,
    pub url: ItemRef,
    pub others: Vec<Worker>,
    pub sharing: Sharing,
}

impl FollowUps {
    pub fn wake(wake: Wake) -> Self {
        Self {
            wakes: wake.into(),
            calls: Vec::new(),
        }
    }

    /// [`Self::wake`] when `woken`, else nothing.
    pub fn wake_if(woken: bool, wake: Wake) -> Self {
        match woken {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    pub fn call(call: FollowUp) -> Self {
        Self::default().then(call)
    }

    pub fn then(mut self, call: FollowUp) -> Self {
        self.calls.push(call);
        self
    }

    /// `self`'s calls, then `later`'s.
    pub fn and(mut self, later: Self) -> Self {
        self.wakes = self.wakes | later.wakes;
        self.calls.extend(later.calls);
        self
    }
}

impl Links {
    /// Runs `follow_ups` after the commit of the change that returned them.
    /// A failed call is logged, and the change it follows stands. Boxed,
    /// since starting a watch runs follow-ups of its own.
    pub fn follow_up<'a>(
        &'a self,
        daemon: &'a dyn Daemon,
        follow_ups: FollowUps,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            for call in follow_ups.calls {
                self.call(daemon, call).await;
            }
            self.signals.wake(follow_ups.wakes);
        })
    }

    async fn call(&self, daemon: &dyn Daemon, call: FollowUp) {
        match call {
            FollowUp::SyncRepository(id) => daemon.repositories().request_sync(&id),
            FollowUp::PublishProgress(id) => daemon.progress().request_publication(&id),
            FollowUp::SettleAgents(id) => self.agent_settles().request(&id),
            FollowUp::CancelConflictingRuns(id, conflicts) => {
                self.cancel_conflicting_runs(daemon, &id, conflicts).await;
            }
            FollowUp::StartWatches(id, items) => {
                self.start_linked_watches_gated(daemon, &id, items).await;
            }
            FollowUp::DeliverAssignment(id, item) => {
                self.deliver_assignment(daemon, &id, &item).await;
            }
            FollowUp::TellOverlaps(overlap) => self.tell_overlaps(daemon, &overlap).await,
            FollowUp::TellPrEnded(ended) => {
                crate::wait::pr_ends::tell_coordinator(daemon, &ended).await;
            }
            FollowUp::PostHeadStatuses(id, heads) => {
                self.post_polled_statuses(daemon, &id, heads).await;
            }
            FollowUp::SyncReviews(id, heads) => {
                for head in heads {
                    if let Err(error) = self.sync_polled_reviews(daemon, &id, &head).await {
                        log!("could not sync the reviews of {}: {error:#}", head.pr);
                    }
                }
            }
        }
    }
}
