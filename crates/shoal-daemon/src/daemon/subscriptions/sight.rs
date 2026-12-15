//! What a subscription's caller sees of the view's records: the topics it
//! asked for, and within them the records of the spaces it reads and
//! controls.
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::callers::Requester;
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::approvals::DecisionStatus;
use shoal_protocol::subscriptions::changes::Member;
use shoal_protocol::subscriptions::records::{Record, Topic};
use shoal_protocol::subscriptions::replica::Selection;

use crate::daemon::{Manager, scope::Caller};

/// What a caller sees, as of one batch of changes. A space set of none
/// takes every space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sight {
    topics: HashSet<Topic>,
    read: Option<HashSet<SpaceId>>,
    controlled: Option<HashSet<SpaceId>>,
    /// The repository of a caller that sees its own alone.
    repository: Option<RepositoryId>,
    every_space: bool,
    users_alerts: bool,
}

impl Sight {
    /// What `caller` sees now of `topics`, and of the spaces when it
    /// `follows_items`, whose records name them, read only as far as they
    /// need.
    pub async fn load(
        manager: &Manager,
        caller: &Caller,
        topics: &HashSet<Topic>,
        follows_items: bool,
    ) -> Result<Self> {
        let coordination = &manager.coordination;
        let reads_spaces =
            follows_items || topics.iter().any(|topic| *topic != Topic::Repositories);
        let (read, controlled) = match reads_spaces {
            true => (
                coordination
                    .visible_space_ids(manager, caller, Need::Read(Reading::Only))
                    .await?,
                coordination
                    .visible_space_ids(manager, caller, Need::ReadControlled(Reading::Only))
                    .await?,
            ),
            false => (Some(HashSet::new()), Some(HashSet::new())),
        };
        let repository = match topics.contains(&Topic::Repositories) {
            true => coordination.caller_repository(caller).await?,
            false => None,
        };
        let users_alerts = topics.contains(&Topic::Alerts)
            && coordination.reads_users_alerts(manager, caller).await;
        Ok(Self {
            topics: topics.clone(),
            read,
            controlled,
            repository,
            every_space: caller.controls_every_space(),
            users_alerts,
        })
    }

    /// Whether the caller sees the user's alerts.
    pub fn users_alerts(&self) -> bool {
        self.users_alerts
    }

    /// The spaces the caller reads; none for every space.
    pub fn read_spaces(&self) -> Option<&HashSet<SpaceId>> {
        self.read.as_ref()
    }

    fn reads(&self, space: &SpaceId) -> bool {
        self.read.as_ref().is_none_or(|read| read.contains(space))
    }

    fn controls(&self, space: &SpaceId) -> bool {
        (self.controlled.as_ref()).is_none_or(|controlled| controlled.contains(space))
    }

    fn reads_any(&self, spaces: &[SpaceId]) -> bool {
        spaces.iter().any(|space| self.reads(space))
    }

    fn controls_any(&self, spaces: &[SpaceId]) -> bool {
        spaces.iter().any(|space| self.controls(space))
    }
}

impl Selection for Sight {
    fn selects(&self, member: &Member) -> bool {
        let Some(topic) = topic(&member.record) else {
            return false;
        };
        if !self.topics.contains(&topic) {
            return false;
        }
        match &member.record {
            Record::Repository(repository) => {
                (self.repository.as_ref()).is_none_or(|own| *own == repository.id)
            }
            Record::Space(_) | Record::Sessions(_) | Record::Link(_) => {
                self.reads_any(&member.spaces)
            }
            // A subscription carries an open thread once it has a post; a
            // pending review's comment reaches only the side that writes it.
            Record::Thread(thread) => {
                thread.resolution.is_none()
                    && !thread.posts.is_empty()
                    && (self.controls(&thread.space_id)
                        || (thread.numbers.iter()).any(|party| self.controls(&party.space_id)))
                    && match (thread.held, thread.opener_id()) {
                        (false, _) => true,
                        (true, Some(writer)) => self.controls(writer),
                        (true, None) => self.every_space,
                    }
            }
            // A subscription carries the requests that wait for a decision
            // and the unread alerts to spaces' agents.
            Record::Approval(request) => {
                request.status == DecisionStatus::Pending
                    && (self.every_space || self.controls(&request.space_id))
            }
            Record::Alert(_) if member.spaces.is_empty() => self.users_alerts,
            Record::Alert(alert) => !alert.read && self.controls_any(&member.spaces),
            Record::LogEntry(_) | Record::OpenItems(_) | Record::OpenItem(_) => false,
        }
    }
}

/// The topic that carries `record`; none for a record the view lacks.
fn topic(record: &Record) -> Option<Topic> {
    Some(match record {
        Record::Repository(_) => Topic::Repositories,
        Record::Space(_) => Topic::Spaces,
        Record::Link(_) => Topic::Links,
        Record::Sessions(_) => Topic::Sessions,
        Record::Thread(_) => Topic::Threads,
        Record::Approval(_) => Topic::Approvals,
        Record::Alert(_) => Topic::Alerts,
        Record::LogEntry(_) | Record::OpenItems(_) | Record::OpenItem(_) => return None,
    })
}
