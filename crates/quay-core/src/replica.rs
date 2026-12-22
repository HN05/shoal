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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Source(String);

impl Source {
    pub fn local() -> Self {
        Self("local".to_owned())
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn open_items(repository: &RepositoryId) -> Self {
        Self(format!("open_items/{repository}"))
    }

    pub fn is_local(&self) -> bool {
        *self == Self::local()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SourceState {
    pub reachable: bool,
    pub last_current: Option<UnixTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stale {
    pub last_current: Option<UnixTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaBatch {
    pub source: Source,
    pub replaces: bool,
    pub records: Vec<Record>,
    pub removed: Vec<RecordKey>,
    pub state: SourceState,
}

impl ReplicaBatch {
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicaContents {
    pub records: Vec<(Source, Record)>,
    pub sources: Vec<(Source, SourceState)>,
}

/// The records each source reports, by key and then source, so that one
/// source's snapshot or removal never drops another source's copy of a
/// record. Readers show a reachable source's copy, else the first source's.
#[derive(Debug, Clone, Default)]
pub struct Replica {
    records: BTreeMap<RecordKey, BTreeMap<Source, Record>>,
    sources: BTreeMap<Source, SourceState>,
}

impl Replica {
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
        let records = (self.records.values().flatten())
            .map(|(source, record)| (source.clone(), record.clone()))
            .collect();
        let sources = (self.sources.iter())
            .map(|(source, state)| (source.clone(), *state))
            .collect();
        ReplicaContents { records, sources }
    }

    pub fn apply(&mut self, batch: &ReplicaBatch) {
        if batch.replaces {
            self.records.retain(|_, copies| {
                copies.remove(&batch.source);
                !copies.is_empty()
            });
        }
        for record in &batch.records {
            self.insert(batch.source.clone(), record.clone());
        }
        for key in &batch.removed {
            self.remove(&batch.source, key);
        }
        self.sources.insert(batch.source.clone(), batch.state);
    }

    fn insert(&mut self, source: Source, record: Record) {
        let copies = self.records.entry(record.key()).or_default();
        copies.insert(source, record);
    }

    fn remove(&mut self, source: &Source, key: &RecordKey) {
        let Some(copies) = self.records.get_mut(key) else {
            return;
        };
        copies.remove(source);
        if copies.is_empty() {
            self.records.remove(key);
        }
    }

    fn shown(&self, key: &RecordKey) -> Option<(&Source, &Record)> {
        self.shown_of(self.records.get(key)?)
    }

    fn shown_of<'a>(
        &self,
        copies: &'a BTreeMap<Source, Record>,
    ) -> Option<(&'a Source, &'a Record)> {
        let reachable = |source: &Source| self.source_state(source).unwrap_or_default().reachable;
        (copies.iter().find(|(source, _)| reachable(source))).or_else(|| copies.iter().next())
    }

    pub fn source_state(&self, source: &Source) -> Option<SourceState> {
        self.sources.get(source).copied()
    }

    pub fn stale(&self, key: &RecordKey) -> Option<Stale> {
        let (source, _) = self.shown(key)?;
        let state = self.source_state(source).unwrap_or_default();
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
            .filter_map(|(_, copies)| Some(self.shown_of(copies)?.1))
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
        match self.shown(&key)?.1 {
            Record::Space(space) => Some(space),
            _ => None,
        }
    }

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

    pub fn repository_items(&self, repository: &RepositoryId) -> Option<&RepositoryItems> {
        let key = RecordKey {
            kind: RecordKind::OpenItems,
            id: repository.to_string(),
        };
        match self.shown(&key)?.1 {
            Record::OpenItems(items) => Some(items),
            _ => None,
        }
    }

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
