use std::collections::BTreeSet;

use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::approvals::ApprovalRequest;

use crate::{Coordination, daemon::Daemon};

#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    user_alerted: bool,
    calls: Vec<FollowUp>,
}

#[derive(Debug, PartialEq)]
pub enum FollowUp {
    KeepCodeVersions(RepositoryId, BTreeSet<SpaceId>),
    AnnounceApproval(Box<ApprovalRequest>),
    TellRequester(Box<ApprovalRequest>),
    PruneProposalFiles(Box<ApprovalRequest>),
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

    pub fn and(mut self, later: Self) -> Self {
        self.wakes = self.wakes | later.wakes;
        self.user_alerted |= later.user_alerted;
        self.calls.extend(later.calls);
        self
    }

    pub(crate) fn alert_user(&mut self) {
        self.user_alerted = true;
    }

    pub(crate) fn add_wake(&mut self, wake: Wake) {
        self.wakes = self.wakes | wake;
    }

    pub(crate) fn add(&mut self, call: FollowUp) {
        self.calls.push(call);
    }
}

impl From<shoal_daemon_base::notifications::Alerted> for FollowUps {
    fn from(alerted: shoal_daemon_base::notifications::Alerted) -> Self {
        Self {
            wakes: alerted.wakes,
            user_alerted: alerted.user,
            calls: Vec::new(),
        }
    }
}

impl Coordination {
    /// The wakes go first, so a slow call, such as one to another machine,
    /// delays no wait here.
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
            FollowUp::KeepCodeVersions(repository, spaces) => {
                self.keep_code_versions(daemon, &repository, spaces).await;
            }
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
