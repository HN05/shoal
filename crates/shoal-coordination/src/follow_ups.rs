//! What follows a committed change of coordination's records, as values the
//! change's writer returns and [`Coordination::follow_up`] runs after the
//! commit. See `docs/design/daemon.md#transactions`.
use std::collections::BTreeSet;

use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::approvals::ApprovalRequest;

use crate::{Coordination, daemon::Daemon, threads::Elsewhere};

/// The follow-ups of one or more changes: the wakes, then the calls in the
/// order they were added.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    /// Whether an alert to the user was recorded, which wakes those who
    /// follow the user's alerts.
    user_alerted: bool,
    calls: Vec<FollowUp>,
}

/// A call into another subsystem, or into coordination's own work outside
/// the store, that a change causes.
#[derive(Debug, PartialEq)]
pub enum FollowUp {
    /// Pass a thread's alert up to its space on another machine.
    PassUp(Elsewhere),
    /// Keep the versions of the code that posts of the spaces of a
    /// repository point at.
    KeepCodeVersions(RepositoryId, BTreeSet<SpaceId>),
    /// Have the reviewer answer the posts that wait for it.
    AnswerPosts,
    /// Tell the decider of a routed request about it, or else the user.
    AnnounceApproval(Box<ApprovalRequest>),
    /// Tell the space that made a request of its decision.
    TellRequester(Box<ApprovalRequest>),
    /// Delete the files a withdrawn proposal kept.
    PruneProposalFiles(Box<ApprovalRequest>),
    /// Tell the decider of a withdrawn request that it needs no decision.
    AnnounceWithdrawal(Box<ApprovalRequest>),
}

impl FollowUps {
    pub fn wake(wake: Wake) -> Self {
        Self {
            wakes: wake.into(),
            ..Self::default()
        }
    }

    pub fn call(call: FollowUp) -> Self {
        Self::default().then(call)
    }

    pub fn then(mut self, call: FollowUp) -> Self {
        self.calls.push(call);
        self
    }

    /// `self`'s follow-ups, then `later`'s.
    pub fn and(mut self, later: Self) -> Self {
        self.wakes = self.wakes | later.wakes;
        self.user_alerted |= later.user_alerted;
        self.calls.extend(later.calls);
        self
    }

    /// Add the follow-ups of an alert recorded for the user.
    pub(crate) fn alert_user(&mut self) {
        self.user_alerted = true;
    }

    /// Add `wake`.
    pub(crate) fn add_wake(&mut self, wake: Wake) {
        self.wakes = self.wakes | wake;
    }

    /// Add `call`, after those added before.
    pub(crate) fn add(&mut self, call: FollowUp) {
        self.calls.push(call);
    }
}

#[cfg(test)]
impl FollowUps {
    /// The calls, which tests read where they cannot build one whole.
    pub(crate) fn calls(&self) -> &[FollowUp] {
        &self.calls
    }
}

impl Coordination {
    /// Runs `follow_ups` after the commit of the change that returned them.
    /// The wakes go first, so a slow call, such as one to another machine,
    /// delays no wait here. A failed call is logged, and the change it
    /// follows stands.
    pub async fn follow_up(&self, daemon: &dyn Daemon, follow_ups: FollowUps) {
        if follow_ups.user_alerted {
            self.notifications.recorded();
        }
        self.signals.wake(follow_ups.wakes);
        for call in follow_ups.calls {
            self.call(daemon, call).await;
        }
    }

    async fn call(&self, daemon: &dyn Daemon, call: FollowUp) {
        match call {
            FollowUp::PassUp(elsewhere) => self.pass_up_thread_alert(daemon, elsewhere).await,
            FollowUp::KeepCodeVersions(repository, spaces) => {
                self.keep_code_versions(daemon, &repository, spaces).await;
            }
            FollowUp::AnswerPosts => daemon.reviews().answer_posts(),
            FollowUp::AnnounceApproval(request) => self.announce_approval(daemon, &request).await,
            FollowUp::TellRequester(request) => self.tell_requester(daemon, &request).await,
            FollowUp::PruneProposalFiles(request) => {
                daemon.links().prune_proposal_files(&request).await;
            }
            FollowUp::AnnounceWithdrawal(request) => {
                self.announce_withdrawal(daemon, &request).await;
            }
        }
    }
}
