use futures_util::future::BoxFuture;
use shoal_daemon_base::log;
use shoal_daemon_base::notifications::Alerted;
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::{
    Links,
    daemon::Daemon,
    head_statuses::PolledHead,
    wait::{conflict_cancels::Conflict, pr_ends::PrEnded},
};

#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    /// Wake the followers of the user's alerts: space 0 took a new one.
    user_alerted: bool,
    calls: Vec<FollowUp>,
}

#[derive(Debug, PartialEq)]
pub enum FollowUp {
    SyncRepository(RepositoryId),
    PublishProgress(SpaceId),
    SettleAgents(SpaceId),
    CancelConflictingRuns(SpaceId, Vec<Conflict>),
    StartWatches(SpaceId, Vec<ItemRef>),
    DeliverAssignment(SpaceId, ItemRef),
    TellPrEnded(PrEnded),
    PostHeadStatuses(SpaceId, Vec<PolledHead>),
    /// Each PR's reviews belong to its workspace, not to the space that
    /// follows it.
    SyncReviews(SpaceId, Vec<PolledHead>),
}

impl FollowUps {
    pub fn wake(wake: Wake) -> Self {
        Self {
            wakes: wake.into(),
            ..Self::default()
        }
    }

    /// What follows an alert the change recorded.
    pub fn alerted(alerted: Alerted) -> Self {
        Self {
            wakes: alerted.wakes,
            user_alerted: alerted.user,
            calls: Vec::new(),
        }
    }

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

    pub fn and(mut self, later: Self) -> Self {
        self.wakes = self.wakes | later.wakes;
        self.user_alerted |= later.user_alerted;
        self.calls.extend(later.calls);
        self
    }
}

impl Links {
    /// The wakes go first, so a slow call, such as one to the forge, delays
    /// no agent's alert the change recorded.
    pub fn follow_up<'a>(
        &'a self,
        daemon: &'a dyn Daemon,
        follow_ups: FollowUps,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if follow_ups.user_alerted {
                self.notifications.recorded();
            }
            self.signals.wake(follow_ups.wakes);
            for call in follow_ups.calls {
                self.call(daemon, call).await;
            }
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
