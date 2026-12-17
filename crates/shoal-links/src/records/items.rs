use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Relation, time::UnixTime};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) RecordedKind(StoredItem) kind space_items {
        const REFERENCES: &'static [Reference<StoredItem>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |item| Some(Key::new(item.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredItem>] = &[BY_SPACE];

        fn key(item: &StoredItem) -> Key {
            key(&item.space_id, item.relation.into(), &item.url)
        }

        fn space(item: &StoredItem) -> Option<SpaceId> {
            Some(item.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = RecordedWriter;
    samples = tests::items();
}

const BY_SPACE: Index<StoredItem> = Index {
    name: "by_space",
    key: |item| Some(Key::new(item.space_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredItem {
    space_id: SpaceId,
    relation: StoredRelation,
    kind: LinkKind,
    url: String,
    position: u64,
    #[serde(flatten)]
    details: Details,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum StoredRelation {
    Opened,
    Related,
    Subject,
}

impl StoredRelation {
    fn of(relation: Relation) -> Result<Self> {
        match relation {
            Relation::Opened => Ok(Self::Opened),
            Relation::Related => Ok(Self::Related),
            Relation::Assigned => bail!("an assigned item is linked through its watch"),
        }
    }
}

impl From<StoredRelation> for Relation {
    fn from(relation: StoredRelation) -> Self {
        match relation {
            StoredRelation::Opened => Self::Opened,
            StoredRelation::Related | StoredRelation::Subject => Self::Related,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct Details {
    title: Option<String>,
    created_at: UnixTime,
}

fn key(id: &SpaceId, relation: Relation, url: &str) -> Key {
    Key::of(&[id.as_str(), relation.as_str(), url])
}

pub struct Recorded {
    pub relation: Relation,
    pub kind: LinkKind,
    pub url: ItemRef,
    pub title: Option<String>,
}

pub fn of_space(state: &State, id: &SpaceId) -> Result<Vec<Recorded>> {
    (in_order(stored_of(state, id)).into_iter())
        .map(|item| {
            Ok(Recorded {
                relation: item.relation.into(),
                kind: item.kind,
                url: ItemRef::parse_kind(item.kind, &item.url)?,
                title: item.details.title.clone(),
            })
        })
        .collect()
}

pub(crate) fn subjects(state: &State) -> impl Iterator<Item = (&SpaceId, &str)> {
    state
        .all::<RecordedKind>()
        .filter(|item| item.relation == StoredRelation::Subject)
        .map(|item| (&item.space_id, item.url.as_str()))
}

pub(crate) fn subject<'s>(state: &'s State, id: &SpaceId) -> Option<&'s str> {
    stored_of(state, id)
        .find(|item| item.relation == StoredRelation::Subject)
        .map(|item| item.url.as_str())
}

pub(crate) fn mark_subject(tx: &Write<'_>, id: &SpaceId, url: &str) {
    let state = tx.state();
    for kept in stored_of(&state, id)
        .filter(|item| item.relation == StoredRelation::Subject || item.url == url)
    {
        let mut item = kept.clone();
        item.relation = if item.url == url {
            StoredRelation::Subject
        } else {
            StoredRelation::Related
        };
        tx.put(&RecordedWriter::new(), item);
    }
}

fn stored_of<'s>(state: &'s State, id: &SpaceId) -> impl Iterator<Item = &'s StoredItem> {
    state.find::<RecordedKind>(&BY_SPACE, &Key::new(id.as_str()))
}

pub fn spaces(state: &State) -> impl Iterator<Item = SpaceId> {
    (state.all::<RecordedKind>()).map(|item| item.space_id.clone())
}

pub fn records_url(state: &State, id: &SpaceId, url: &str) -> bool {
    stored_of(state, id).any(|item| item.url == url)
}

fn relations_of(items: &[Recorded], url: &str) -> Vec<Relation> {
    (items.iter())
        .filter(|item| item.url.url() == url)
        .map(|item| item.relation)
        .collect()
}

fn in_order<'s>(items: impl Iterator<Item = &'s StoredItem>) -> Vec<&'s StoredItem> {
    let mut items: Vec<_> = items.collect();
    items.sort_by_key(|item| (item.details.created_at, item.position));
    items
}

pub fn record(
    tx: &Write<'_>,
    id: &SpaceId,
    (relation, kind, url): (Relation, LinkKind, &str),
    title: Option<&str>,
    now: UnixTime,
) -> Result<bool> {
    let state = tx.state();
    let kept = state.get::<RecordedKind>(&key(id, relation, url));
    let item = match kept {
        Some(kept) => StoredItem {
            details: recorded(Some(kept.details.clone()), title, now),
            ..kept.clone()
        },
        None => StoredItem {
            space_id: id.clone(),
            relation: StoredRelation::of(relation)?,
            kind,
            url: url.to_owned(),
            position: (stored_of(&state, id).map(|item| item.position + 1))
                .max()
                .unwrap_or(0),
            details: recorded(None, title, now),
        },
    };
    tx.put(&RecordedWriter::new(), item);
    Ok(kept.is_none())
}

fn recorded(kept: Option<Details>, title: Option<&str>, now: UnixTime) -> Details {
    let title = title.map(str::to_owned);
    match kept {
        Some(kept) => Details {
            title: title.or(kept.title),
            ..kept
        },
        None => Details {
            title,
            created_at: now,
        },
    }
}

pub fn retitle(tx: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> Result<()> {
    let state = tx.state();
    for relation in relations_of(&of_space(&state, id)?, url) {
        if let Some(kept) = state.get::<RecordedKind>(&key(id, relation, url)) {
            let mut item = kept.clone();
            item.details.title = Some(title.to_owned());
            tx.put(&RecordedWriter::new(), item);
        }
    }
    Ok(())
}

pub fn remove(
    tx: &Write<'_>,
    id: &SpaceId,
    matches: impl Fn(Relation, LinkKind, &str) -> bool,
) -> Vec<(Relation, LinkKind, String)> {
    let state = tx.state();
    let removed: Vec<_> = (in_order(stored_of(&state, id)).into_iter())
        .filter(|item| matches(item.relation.into(), item.kind, &item.url))
        .map(|item| (item.relation.into(), item.kind, item.url.clone()))
        .collect();
    for (relation, _, url) in &removed {
        tx.remove(&RecordedWriter::new(), &key(id, *relation, url));
    }
    removed
}

#[cfg(test)]
mod tests;
