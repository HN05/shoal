use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge::updates::WatchRecord;
use shoal_forge_types::updates::SnapshotState;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::watch_ids::WatchId;
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::time::UnixTime;
use shoal_protocol::watches::WatchedChanges;
use shoal_selectors::{Path, Selector};
use shoal_store::space_records::SpaceKind;
use shoal_store::{
    Key, State, Write,
    kinds::{Index, OnRemove, Reference},
};

use crate::facts::{FactChange, Facts};
use crate::identity::Identity;

const WATCHES_BY_OWNER: Index<StoredWatch> = Index {
    name: "watches_by_owner",
    key: |watch| Some(Key::new(watch.owner.as_str())),
};

const MEMBERS_BY_WATCH: Index<StoredMember> = Index {
    name: "watch_members_by_watch",
    key: |stored| Some(Key::new(stored.watch.as_str())),
};

const CHANGES_BY_OWNER: Index<StoredChange> = Index {
    name: "watch_changes_by_owner",
    key: |change| Some(Key::new(change.owner.as_str())),
};

shoal_store::stored_record! {
    pub(crate) WatchKind(StoredWatch) kind watches {
        const REFERENCES: &'static [Reference<StoredWatch>] = &[Reference::kind::<SpaceKind>(
            "owner",
            |watch| Some(Key::new(watch.owner.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredWatch>] = &[WATCHES_BY_OWNER];

        fn key(watch: &StoredWatch) -> Key {
            Key::new(watch.id.as_str())
        }

        fn space(watch: &StoredWatch) -> Option<SpaceId> {
            Some(watch.owner.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = WatchWriter;
    samples = tests::watches();
}

shoal_store::stored_record! {
    pub(crate) MemberKind(StoredMember) kind watch_members {
        const REFERENCES: &'static [Reference<StoredMember>] = &[Reference::kind::<WatchKind>(
            "watch",
            |stored| Some(Key::new(stored.watch.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredMember>] = &[MEMBERS_BY_WATCH];

        fn key(stored: &StoredMember) -> Key {
            member_key(&stored.watch, &stored.member.identity)
        }
    }
    schema = crate::SCHEMA;
    writer = MemberWriter;
    samples = tests::members();
}

shoal_store::stored_record! {
    pub(crate) ChangeKind(StoredChange) kind watch_changes {
        const REFERENCES: &'static [Reference<StoredChange>] = &[
            Reference::kind::<SpaceKind>(
                "owner",
                |change| Some(Key::new(change.owner.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<WatchKind>(
                "watch",
                |change| change.watch.as_ref().map(|watch| Key::new(watch.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredChange>] = &[CHANGES_BY_OWNER];

        fn key(change: &StoredChange) -> Key {
            change_key(&change.owner, change.number)
        }

        fn space(change: &StoredChange) -> Option<SpaceId> {
            Some(change.owner.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ChangeWriter;
    samples = tests::changes();
}

shoal_store::stored_record! {
    pub(crate) DeliveryKind(StoredDelivery) kind watch_deliveries {
        const REFERENCES: &'static [Reference<StoredDelivery>] = &[Reference::kind::<SpaceKind>(
            "owner",
            |delivery| Some(Key::new(delivery.owner.as_str())),
            OnRemove::Cascade,
        )];

        fn key(delivery: &StoredDelivery) -> Key {
            Key::new(delivery.owner.as_str())
        }

        fn space(delivery: &StoredDelivery) -> Option<SpaceId> {
            Some(delivery.owner.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = DeliveryWriter;
    samples = tests::deliveries();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredWatch {
    pub(crate) id: WatchId,
    pub(crate) owner: SpaceId,
    /// Whole, so that it reaches the same whatever reads it.
    pub(crate) path: Path,
    /// The entity the path starts from, which it follows when that
    /// entity's number changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) root: Option<Identity>,
    pub(crate) on: WatchedChanges,
    pub(crate) created_at: UnixTime,
    /// Whether it read its members yet, which its first read reports
    /// nothing of.
    #[serde(default)]
    pub(crate) begun: bool,
    /// None once a look read it since its space was last done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) suspended: Option<Suspension>,
    /// What it could not read when it last tried.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unread: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Suspension {
    pub(crate) since: UnixTime,
    /// The completions since, which tell a look from before the last of
    /// them.
    pub(crate) completions: u32,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredMember {
    pub(crate) watch: WatchId,
    pub(crate) member: Member,
}

/// What a watch last saw of an entity.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub identity: Identity,
    pub selector: Selector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// None until they were read once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    /// The sources that listed only part of their members when one listed
    /// it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
    /// Whether nothing read it since its watch was suspended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub behind: bool,
    /// Whether its position started after its facts were read, so that only
    /// the next facts tell what changed between the two.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
}

/// How far a watch read the history of an entity.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Position {
    Event {
        /// The history the numbers count in: another machine numbers its
        /// own.
        source: String,
        last: i64,
    },
    Item {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<SnapshotState>,
        record: Box<WatchRecord>,
    },
}

/// A change a space has yet to hear of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredChange {
    pub(crate) owner: SpaceId,
    /// Its place among the changes of its space.
    pub(crate) number: i64,
    /// None once its watch ended with the entity it watched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) watch: Option<WatchId>,
    pub(crate) path: Path,
    pub(crate) heard: Heard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Heard {
    pub identity: Identity,
    pub selector: Selector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub what: What,
    pub at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum What {
    Added {
        state: String,
    },
    Removed,
    /// The space may no longer read it.
    AccessLost,
    Fact(FactChange),
    Event {
        text: String,
    },
    /// Something may have happened that nothing tells of; `now` is what is
    /// known.
    Gap {
        now: String,
    },
}

/// How far a space heard of its changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredDelivery {
    pub(crate) owner: SpaceId,
    /// The number the space's next change takes.
    pub(crate) next: i64,
    /// The alert that tells of changes, until the space reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) alert: Option<SentAlert>,
    /// Changes left out since the last alert, as too many waited.
    #[serde(default)]
    pub(crate) dropped: u64,
    /// Whether a watch was read again after a suspension and nothing told
    /// the space yet of what it missed.
    #[serde(default)]
    pub(crate) catching_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct SentAlert {
    pub(crate) alert: MarkedAlert,
    /// The changes it tells of, by number.
    pub(crate) changes: Vec<i64>,
}

impl StoredDelivery {
    pub(crate) fn new(owner: SpaceId) -> Self {
        Self {
            owner,
            next: 1,
            alert: None,
            dropped: 0,
            catching_up: false,
        }
    }
}

impl StoredWatch {
    pub(crate) fn suspend(&mut self, at: UnixTime) {
        let suspension = self.suspended.get_or_insert(Suspension {
            since: at,
            completions: 0,
        });
        suspension.completions += 1;
    }
}

fn member_key(watch: &WatchId, identity: &Identity) -> Key {
    Key::of(&[watch.as_str(), &identity.to_string()])
}

fn change_key(owner: &SpaceId, number: i64) -> Key {
    Key::of(&[owner.as_str(), &number.to_string()])
}

pub(crate) fn watch<'s>(state: &'s State, id: &WatchId) -> Option<&'s StoredWatch> {
    state.get::<WatchKind>(&Key::new(id.as_str()))
}

pub(crate) fn watches(state: &State) -> Vec<&StoredWatch> {
    in_order(state.all::<WatchKind>())
}

/// Every space with a watch or a change to hear of.
pub(crate) fn owners(state: &State) -> HashSet<SpaceId> {
    let watching = state.all::<WatchKind>().map(|watch| &watch.owner);
    let waiting = state.all::<ChangeKind>().map(|change| &change.owner);
    watching.chain(waiting).cloned().collect()
}

pub(crate) fn watches_of<'s>(state: &'s State, owner: &SpaceId) -> Vec<&'s StoredWatch> {
    in_order(state.find::<WatchKind>(&WATCHES_BY_OWNER, &Key::new(owner.as_str())))
}

/// In the order they were saved, and by path within one second.
fn in_order<'s>(watches: impl Iterator<Item = &'s StoredWatch>) -> Vec<&'s StoredWatch> {
    let mut watches: Vec<_> = watches.collect();
    watches.sort_by_cached_key(|watch| (watch.created_at, watch.path.to_string()));
    watches
}

pub(crate) fn members_of(state: &State, watch: &WatchId) -> Vec<Member> {
    let watch = Key::new(watch.as_str());
    (state.find::<MemberKind>(&MEMBERS_BY_WATCH, &watch))
        .map(|stored| stored.member.clone())
        .collect()
}

pub(crate) fn member_count(state: &State, watch: &WatchId) -> usize {
    let watch = Key::new(watch.as_str());
    state.find::<MemberKind>(&MEMBERS_BY_WATCH, &watch).count()
}

/// The oldest first.
pub(crate) fn changes_of<'s>(state: &'s State, owner: &SpaceId) -> Vec<&'s StoredChange> {
    let owner = Key::new(owner.as_str());
    let mut changes: Vec<_> = (state.find::<ChangeKind>(&CHANGES_BY_OWNER, &owner)).collect();
    changes.sort_by_key(|change| change.number);
    changes
}

pub(crate) fn delivery(state: &State, owner: &SpaceId) -> StoredDelivery {
    (state.get::<DeliveryKind>(&Key::new(owner.as_str())))
        .cloned()
        .unwrap_or_else(|| StoredDelivery::new(owner.clone()))
}

pub(crate) fn put_watch(tx: &Write<'_>, watch: StoredWatch) {
    if self::watch(&tx.state(), &watch.id) != Some(&watch) {
        tx.put(&WatchWriter::new(), watch);
    }
}

pub(crate) fn remove_watch(tx: &Write<'_>, id: &WatchId) {
    tx.remove(&WatchWriter::new(), &Key::new(id.as_str()));
}

/// Remove `watch`, whose path no longer reaches anything, and keep what
/// waits to be told of it.
pub(crate) fn end_watch(tx: &Write<'_>, watch: &StoredWatch) {
    for change in changes_of(&tx.state(), &watch.owner) {
        if change.watch.as_ref() == Some(&watch.id) {
            let mut change = change.clone();
            change.watch = None;
            put_change(tx, change);
        }
    }
    remove_watch(tx, &watch.id);
}

pub(crate) fn put_delivery(tx: &Write<'_>, delivery: StoredDelivery) {
    if self::delivery(&tx.state(), &delivery.owner) != delivery {
        tx.put(&DeliveryWriter::new(), delivery);
    }
}

pub(crate) fn put_change(tx: &Write<'_>, change: StoredChange) {
    tx.put(&ChangeWriter::new(), change);
}

pub(crate) fn remove_changes(tx: &Write<'_>, owner: &SpaceId, numbers: &[i64]) {
    for number in numbers {
        tx.remove(&ChangeWriter::new(), &change_key(owner, *number));
    }
}

/// Replace the members of `watch`, writing only those that differ, so that
/// a read that changes nothing commits nothing.
pub(crate) fn replace_members(tx: &Write<'_>, watch: &WatchId, members: Vec<Member>) {
    let state = tx.state();
    let kept: HashSet<_> = (members.iter())
        .map(|member| member_key(watch, &member.identity))
        .collect();
    let by_watch = Key::new(watch.as_str());
    for stored in state.find::<MemberKind>(&MEMBERS_BY_WATCH, &by_watch) {
        let key = member_key(watch, &stored.member.identity);
        if !kept.contains(&key) {
            tx.remove(&MemberWriter::new(), &key);
        }
    }
    for member in members {
        let key = member_key(watch, &member.identity);
        let before = state.get::<MemberKind>(&key);
        if before.is_none_or(|before| !same(&before.member, &member)) {
            tx.put(
                &MemberWriter::new(),
                StoredMember {
                    watch: watch.clone(),
                    member,
                },
            );
        }
    }
}

/// An item's snapshot holds what only its JSON compares.
fn same(before: &Member, now: &Member) -> bool {
    let json = |member: &Member| serde_json::to_value(member).ok();
    json(before) == json(now)
}

#[cfg(test)]
pub(crate) mod tests;
