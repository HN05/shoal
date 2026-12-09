//! The records a subscription covers, as they are now: those of the topics
//! it asked for that its caller may read.
use shoal_ids::space_ids::SpaceId;
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use shoal_daemon_base::callers::reach::Question;

use super::{agents, open_items::OpenItemFollows};
use crate::{
    daemon::{Manager, approvals::DecisionStatus, scope::Caller},
    model::{Relation, Space},
};
use shoal_daemon_base::callers::Requester;
use shoal_forge::updates::Snapshot;
use shoal_protocol::{
    log::LogTopic,
    subscriptions::records::{
        Check, Link, LookupError, Record, RecordKey, ReportedSessions, SpaceRecord, Topic,
    },
};

/// Records by key, each with its JSON, which tells a changed one apart.
pub(super) type Records = BTreeMap<RecordKey, (Record, serde_json::Value)>;

/// The topics a subscription covers: those it asked for, and the log of a
/// space it may read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Topics {
    topics: HashSet<Topic>,
    log: Option<LogTopic>,
}

impl Topics {
    pub(super) fn new(topics: &[Topic], log: Option<LogTopic>) -> Self {
        let topics = topics.iter().copied().collect();
        Self { topics, log }
    }

    fn has(&self, topic: Topic) -> bool {
        self.topics.contains(&topic)
    }
}

/// The records of `topics` and of the open items `follows` follows that
/// `caller` may read.
pub(super) async fn take(
    manager: &Manager,
    caller: &Caller,
    topics: &Topics,
    follows: &OpenItemFollows,
) -> Result<Records> {
    let visible = Visible::load(manager, caller, topics, follows).await?;
    let mut found = Vec::new();
    if topics.has(Topic::Repositories) {
        found.extend(repositories(manager, caller).await?);
    }
    if topics.has(Topic::Spaces) {
        found.extend(space_records(manager, &visible.read).await?);
    }
    if topics.has(Topic::Links) {
        found.extend(links(manager, &visible.read).await?);
    }
    if topics.has(Topic::Sessions) {
        found.extend(sessions(manager, &visible.read).await?);
    }
    if topics.has(Topic::Threads) {
        found.extend(threads(manager, caller, &visible).await?);
    }
    if topics.has(Topic::Approvals) {
        found.extend(approvals(manager, caller, &visible).await?);
    }
    if topics.has(Topic::Alerts) {
        found.extend(alerts(manager, caller, &visible).await?);
    }
    if !follows.is_empty() {
        found.extend(follows.records(manager, caller, &visible.read).await?);
    }
    if let Some(log) = &topics.log {
        let entries = manager
            .log(log.space.as_ref(), log.filter, log.limit)
            .await?;
        found.extend(
            entries
                .into_iter()
                .map(|entry| Record::LogEntry(Box::new(entry))),
        );
    }
    let mut records = Records::new();
    for record in found {
        let value = serde_json::to_value(&record)?;
        records.insert(record.key(), (record, value));
    }
    Ok(records)
}

/// The spaces a caller may read, and those it controls, whose threads,
/// approval requests and alerts it takes part in: every space, or those of
/// a scoped caller, read only for the topics that need them.
#[derive(Default)]
struct Visible {
    read: Vec<Space>,
    controlled: Vec<Space>,
}

impl Visible {
    async fn load(
        manager: &Manager,
        caller: &Caller,
        topics: &Topics,
        follows: &OpenItemFollows,
    ) -> Result<Self> {
        let reading_spaces = [
            Topic::Spaces,
            Topic::Links,
            Topic::Sessions,
            Topic::Threads,
            Topic::Approvals,
            Topic::Alerts,
        ];
        if follows.is_empty() && !reading_spaces.into_iter().any(|topic| topics.has(topic)) {
            return Ok(Self::default());
        }
        let coordination = &manager.coordination;
        Ok(Self {
            read: (coordination.visible_spaces(manager, caller, Question::Read)).await?,
            controlled: (coordination.visible_spaces(manager, caller, Question::Control)).await?,
        })
    }

    /// Whether the caller controls the space `id`.
    fn controls(&self, id: &SpaceId) -> bool {
        self.controlled.iter().any(|space| space.id == *id)
    }
}

/// Every repository, or a scoped caller's own, as listing them shows.
async fn repositories(manager: &Manager, caller: &Caller) -> Result<Vec<Record>> {
    Ok(manager
        .coordination
        .visible_repositories(manager, caller)
        .await?
        .into_iter()
        .map(Record::Repository)
        .collect())
}

async fn space_records(manager: &Manager, spaces: &[Space]) -> Result<Vec<Record>> {
    let agents = agents::load(manager).await?;
    Ok(spaces
        .iter()
        .map(|space| {
            Record::Space(Box::new(SpaceRecord {
                agent: agents.activity(space),
                space: space.clone(),
            }))
        })
        .collect())
}

async fn links(manager: &Manager, spaces: &[Space]) -> Result<Vec<Record>> {
    let mut activity = item_activity(manager);
    Ok(spaces
        .iter()
        .flat_map(|space| {
            let observed = activity.remove(&space.id).unwrap_or_default();
            space_links(space, &observed)
        })
        .map(|link| Record::Link(Box::new(link)))
        .collect())
}

/// Each item `space` links, with what the daemon last observed of it on its
/// forge, from `activity` by URL.
fn space_links(space: &Space, activity: &HashMap<String, Snapshot>) -> Vec<Link> {
    let links = &space.links;
    let assigned = (links.issues.iter().chain(&links.prs)).map(|item| {
        (
            Relation::Assigned,
            item.kind(),
            &item.url,
            item.title.clone(),
        )
    });
    let recorded = [
        (Relation::Opened, &links.opened),
        (Relation::Related, &links.related),
    ]
    .into_iter()
    .flat_map(|(relation, items)| {
        items
            .iter()
            .map(move |item| (relation, item.kind(), &item.url, item.title.clone()))
    });
    assigned
        .chain(recorded)
        .map(|(relation, kind, url, title)| {
            let observed = activity.get(url.url());
            Link {
                id: format!("{}/{relation}/{url}", space.id),
                space_id: space.id.clone(),
                kind,
                url: url.clone(),
                relation,
                title,
                state: observed.and_then(Snapshot::state),
                head: observed.and_then(Snapshot::head).cloned(),
                checks: observed.map_or_else(Vec::new, checks),
                conflict: observed.and_then(Snapshot::head_conflict),
                lookup_errors: observed.map_or_else(Vec::new, lookup_errors),
            }
        })
        .collect()
}

/// The CI checks of a PR's head, as the daemon last observed them.
fn checks(observed: &Snapshot) -> Vec<Check> {
    observed
        .head_checks()
        .map(|(name, state)| Check {
            name: name.into(),
            state,
            complete: state.complete(),
        })
        .collect()
}

/// What the daemon could not read of an item when it last looked.
fn lookup_errors(observed: &Snapshot) -> Vec<LookupError> {
    observed
        .errors()
        .map(|(source, message)| LookupError {
            source: source.into(),
            message: message.into(),
        })
        .collect()
}

/// The sessions the agents of each of `spaces` reported.
async fn sessions(manager: &Manager, spaces: &[Space]) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    for space in spaces {
        records.push(Record::Sessions(ReportedSessions {
            space_id: space.id.clone(),
            sessions: manager.spaces.reported_sessions(&space.id).await?,
        }));
    }
    Ok(records)
}

/// The open threads with a post of the visible spaces, but a pending
/// review's comments that `caller` does not read.
async fn threads(manager: &Manager, caller: &Caller, visible: &Visible) -> Result<Vec<Record>> {
    let mut found = Vec::new();
    for thread in manager.coordination.open_threads().await? {
        if visible.controls(&thread.space_id)
            && manager
                .coordination
                .reads_held(manager, caller, &thread)
                .await?
        {
            found.push(Record::Thread(Box::new(thread)));
        }
    }
    Ok(found)
}

/// Pending approval requests: all of them for the user, including issue
/// proposals that outlive their space, and for a scoped caller those its
/// visible spaces made.
async fn approvals(manager: &Manager, caller: &Caller, visible: &Visible) -> Result<Vec<Record>> {
    Ok(manager
        .coordination
        .approval_requests(manager, None)
        .await?
        .into_iter()
        .filter(|request| {
            request.status == DecisionStatus::Pending
                && (caller.controls_every_space() || visible.controls(&request.space_id))
        })
        .map(|request| Record::Approval(Box::new(request)))
        .collect())
}

/// Unread alerts to the agents of the visible spaces, and every alert to
/// the user for a caller that may read them.
async fn alerts(manager: &Manager, caller: &Caller, visible: &Visible) -> Result<Vec<Record>> {
    let mut alerts: Vec<Record> = (manager.store)
        .read(crate::daemon::messages::every_unread)
        .await?
        .into_iter()
        .filter(|alert| {
            (alert.recipient.as_ref()).is_some_and(|recipient| visible.controls(&recipient.id))
        })
        .map(Record::Alert)
        .collect();
    if manager
        .coordination
        .reads_users_alerts(manager, caller)
        .await
    {
        let users = manager.notifications.list(false, u32::MAX).await?;
        alerts.extend(users.into_iter().map(Record::Alert));
    }
    Ok(alerts)
}

/// What the daemon last observed of each linked item on its forge, by space
/// ID and URL.
fn item_activity(manager: &Manager) -> HashMap<SpaceId, HashMap<String, Snapshot>> {
    let rows = shoal_links::wait::followed::observed_items(&manager.store.state());
    let mut activity: HashMap<SpaceId, HashMap<String, Snapshot>> = HashMap::new();
    for (space, url, snapshot) in rows {
        activity.entry(space).or_default().insert(url, snapshot);
    }
    activity
}
