//! The records a client knows, as the sources it subscribes to reported
//! them, and how current each source's records are.
pub mod store;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::Alert,
    approvals::ApprovalRequest,
    item_numbers::ItemNumber,
    model::Repository,
    subscriptions::{
        Update,
        records::{Link, OpenItem, Record, RecordKey, RecordKind, RepositoryItems, SpaceRecord},
    },
    threads::Thread,
    time::UnixTime,
};

/// What records arrive through, such as the local daemon's subscription.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Source(String);

impl Source {
    /// The daemon of the machine the client runs on.
    pub fn local() -> Self {
        Self("local".to_owned())
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The local daemon's subscription to `repository`'s open items.
    pub fn open_items(repository: &RepositoryId) -> Self {
        Self(format!("open_items/{repository}"))
    }

    /// Whether it is the local daemon's subscription to its topics.
    pub fn is_local(&self) -> bool {
        *self == Self::local()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How current a source's records are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SourceState {
    /// Whether the source reaches the client now.
    pub reachable: bool,
    /// When its records were last known to be current; none before the
    /// first report.
    pub last_current: Option<UnixTime>,
}

/// A record whose source the client cannot reach, with when it was last
/// current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stale {
    pub last_current: Option<UnixTime>,
}

/// One change to a replica: what one report of a source changed, which a
/// store writes as it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaBatch {
    pub source: Source,
    /// Whether it replaces every record of its source, as a snapshot does.
    pub replaces: bool,
    pub records: Vec<Record>,
    pub removed: Vec<RecordKey>,
    pub state: SourceState,
}

impl ReplicaBatch {
    /// The batch that `update`, reported by `source` at `at`, makes.
    pub fn of_update(source: Source, update: Update, at: UnixTime) -> Self {
        let state = SourceState {
            reachable: true,
            last_current: Some(at),
        };
        let (replaces, records, removed) = match update {
            Update::Snapshot { records, .. } => (true, records, Vec::new()),
            Update::Changed(record) => (false, vec![*record], Vec::new()),
            Update::Removed(key) => (false, Vec::new(), vec![key]),
        };
        Self {
            source,
            replaces,
            records,
            removed,
            state,
        }
    }

    /// The batch that marks `source`, in `state` until now, unreachable.
    pub fn of_loss(source: Source, state: SourceState) -> Self {
        Self {
            source,
            replaces: false,
            records: Vec::new(),
            removed: Vec::new(),
            state: SourceState {
                reachable: false,
                ..state
            },
        }
    }
}

/// Everything a replica holds, as a store keeps it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicaContents {
    pub records: Vec<(Source, Record)>,
    pub sources: Vec<(Source, SourceState)>,
}

#[derive(Debug, Clone)]
struct Stored {
    source: Source,
    record: Record,
}

/// The records a client knows, by their keys, and the state of each source.
#[derive(Debug, Clone, Default)]
pub struct Replica {
    records: BTreeMap<RecordKey, Stored>,
    sources: BTreeMap<Source, SourceState>,
}

impl Replica {
    /// A replica of what a store kept. Its sources count as unreachable
    /// until they report again.
    pub fn from_contents(contents: ReplicaContents) -> Self {
        let mut replica = Self::default();
        for (source, state) in contents.sources {
            let state = SourceState {
                reachable: false,
                ..state
            };
            replica.sources.insert(source, state);
        }
        for (source, record) in contents.records {
            replica.insert(source, record);
        }
        replica
    }

    pub fn contents(&self) -> ReplicaContents {
        let records = (self.records.values())
            .map(|stored| (stored.source.clone(), stored.record.clone()))
            .collect();
        let sources = (self.sources.iter())
            .map(|(source, state)| (source.clone(), *state))
            .collect();
        ReplicaContents { records, sources }
    }

    pub fn apply(&mut self, batch: &ReplicaBatch) {
        if batch.replaces {
            self.records
                .retain(|_, stored| stored.source != batch.source);
        }
        for record in &batch.records {
            self.insert(batch.source.clone(), record.clone());
        }
        for key in &batch.removed {
            self.records.remove(key);
        }
        self.sources.insert(batch.source.clone(), batch.state);
    }

    fn insert(&mut self, source: Source, record: Record) {
        self.records.insert(record.key(), Stored { source, record });
    }

    /// The state of `source`; none before it first reported or was lost.
    pub fn source_state(&self, source: &Source) -> Option<SourceState> {
        self.sources.get(source).copied()
    }

    /// Whether the record under `key` is stale, and since when.
    pub fn stale(&self, key: &RecordKey) -> Option<Stale> {
        let stored = self.records.get(key)?;
        let state = self.source_state(&stored.source).unwrap_or_default();
        (!state.reachable).then_some(Stale {
            last_current: state.last_current,
        })
    }

    fn of_kind(&self, kind: RecordKind) -> impl Iterator<Item = &Record> {
        let first = RecordKey {
            kind,
            id: String::new(),
        };
        (self.records.range(first..))
            .take_while(move |(key, _)| key.kind == kind)
            .map(|(_, stored)| &stored.record)
    }

    pub fn repositories(&self) -> impl Iterator<Item = &Repository> {
        self.of_kind(RecordKind::Repository)
            .filter_map(|record| match record {
                Record::Repository(repository) => Some(repository),
                _ => None,
            })
    }

    pub fn spaces(&self) -> impl Iterator<Item = &SpaceRecord> {
        self.of_kind(RecordKind::Space)
            .filter_map(|record| match record {
                Record::Space(space) => Some(space.as_ref()),
                _ => None,
            })
    }

    pub fn space(&self, id: &SpaceId) -> Option<&SpaceRecord> {
        let key = RecordKey {
            kind: RecordKind::Space,
            id: id.to_string(),
        };
        match &self.records.get(&key)?.record {
            Record::Space(space) => Some(space),
            _ => None,
        }
    }

    /// The issues, PRs and CI runs `space` links.
    pub fn links_of<'a>(&'a self, space: &'a SpaceId) -> impl Iterator<Item = &'a Link> {
        self.of_kind(RecordKind::Link)
            .filter_map(|record| match record {
                Record::Link(link) => Some(link.as_ref()),
                _ => None,
            })
            .filter(move |link| link.space_id == *space)
    }

    pub fn threads(&self) -> impl Iterator<Item = &Thread> {
        self.of_kind(RecordKind::Thread)
            .filter_map(|record| match record {
                Record::Thread(thread) => Some(thread.as_ref()),
                _ => None,
            })
    }

    pub fn thread(&self, number: ItemNumber) -> Option<&Thread> {
        self.threads().find(|thread| thread.number == number)
    }

    pub fn approvals(&self) -> impl Iterator<Item = &ApprovalRequest> {
        self.of_kind(RecordKind::Approval)
            .filter_map(|record| match record {
                Record::Approval(approval) => Some(approval.as_ref()),
                _ => None,
            })
    }

    /// When `repository`'s open items were read, while they are known.
    pub fn repository_items(&self, repository: &RepositoryId) -> Option<&RepositoryItems> {
        let key = RecordKey {
            kind: RecordKind::OpenItems,
            id: repository.to_string(),
        };
        match &self.records.get(&key)?.record {
            Record::OpenItems(items) => Some(items),
            _ => None,
        }
    }

    /// The open issues and PRs of `repository` that are known.
    pub fn open_items_of<'a>(
        &'a self,
        repository: &'a RepositoryId,
    ) -> impl Iterator<Item = &'a OpenItem> {
        self.of_kind(RecordKind::OpenItem)
            .filter_map(|record| match record {
                Record::OpenItem(item) => Some(item.as_ref()),
                _ => None,
            })
            .filter(move |item| item.repository_id == *repository)
    }

    pub fn alerts(&self) -> impl Iterator<Item = &Alert> {
        self.of_kind(RecordKind::Alert)
            .filter_map(|record| match record {
                Record::Alert(alert) => Some(alert),
                _ => None,
            })
    }
}

#[cfg(test)]
mod tests;
