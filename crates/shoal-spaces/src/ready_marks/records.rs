use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{ReviewEvent, SpaceEvent};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::forge::items::link::ItemKind;
use crate::forge::items::reference::ItemRef;
use crate::model::ReviewMark;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A space's mark that it, or an item it links, is ready for review,
    /// which goes with the space. Its changes reach the space's journal.
    pub(crate) ReviewKind(StoredMark) kind space_review {
        const REFERENCES: &'static [Reference<StoredMark>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |mark| Some(Key::new(mark.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredMark>] = &[BY_SPACE];

        fn key(mark: &StoredMark) -> Key {
            key(&mark.space_id, mark.url())
        }

        fn space(mark: &StoredMark) -> Option<SpaceId> {
            Some(mark.space_id.clone())
        }

        fn removal_event(mark: &StoredMark) -> Option<(SpaceId, SpaceEvent)> {
            let review = mark.event();
            Some((mark.space_id.clone(), SpaceEvent::ReviewCleared { review }))
        }

        fn change_event(
            _old: Option<&StoredMark>,
            new: &StoredMark,
        ) -> Option<(SpaceId, SpaceEvent)> {
            let review = new.event();
            Some((new.space_id.clone(), SpaceEvent::ReviewReady { review }))
        }
    }
    schema = crate::SCHEMA;
    writer = ReviewWriter;
    samples = tests::marks();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "MarkFields", into = "MarkFields")]
pub(crate) struct StoredMark {
    space_id: SpaceId,
    /// None for the space itself.
    item: Option<MarkedItem>,
    created_at: UnixTime,
}

/// The linked issue or PR a mark marks.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MarkedItem {
    url: String,
    kind: ItemKind,
}

/// A mark as its record keeps it, with both or neither of an item's URL
/// and kind.
#[derive(Serialize, Deserialize, JsonSchema)]
struct MarkFields {
    space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<ItemKind>,
    created_at: UnixTime,
}

impl TryFrom<MarkFields> for StoredMark {
    type Error = anyhow::Error;

    fn try_from(fields: MarkFields) -> Result<Self> {
        let item = match (fields.url, fields.kind) {
            (Some(url), Some(kind)) => Some(MarkedItem { url, kind }),
            (None, None) => None,
            _ => bail!("a mark names both an item's URL and its kind, or neither"),
        };
        let (space_id, created_at) = (fields.space_id, fields.created_at);
        Ok(Self {
            space_id,
            item,
            created_at,
        })
    }
}

impl From<StoredMark> for MarkFields {
    fn from(mark: StoredMark) -> Self {
        let (url, kind) = mark.item.map(|item| (item.url, item.kind)).unzip();
        Self {
            space_id: mark.space_id,
            url,
            kind,
            created_at: mark.created_at,
        }
    }
}

impl StoredMark {
    fn url(&self) -> Option<&str> {
        self.item.as_ref().map(|item| item.url.as_str())
    }

    fn event(&self) -> ReviewEvent {
        ReviewEvent {
            kind: self.item.as_ref().map(|item| item.kind),
            url: self.url().map(str::to_owned),
        }
    }

    fn mark(&self) -> Result<ReviewMark> {
        let url = (self.item.as_ref())
            .map(|item| ItemRef::parse_kind(item.kind.into(), &item.url))
            .transpose()?;
        Ok(ReviewMark {
            kind: self.item.as_ref().map(|item| item.kind),
            url,
            created_at: self.created_at,
            warnings: Vec::new(),
        })
    }
}

const BY_SPACE: Index<StoredMark> = Index {
    name: "by_space",
    key: |mark| Some(Key::new(mark.space_id.as_str())),
};

/// The key of the mark of `url` of the space `id`, the empty URL naming the
/// space's own mark.
fn key(id: &SpaceId, url: Option<&str>) -> Key {
    Key::of(&[id.as_str(), url.unwrap_or_default()])
}

/// The marks of the space `id`, oldest first.
pub(super) fn list(state: &State, id: &SpaceId) -> Result<Vec<ReviewMark>> {
    let index = Key::new(id.as_str());
    let marks = (state.find::<ReviewKind>(&BY_SPACE, &index))
        .map(StoredMark::mark)
        .collect::<Result<_>>()?;
    Ok(oldest_first(marks))
}

/// `marks` by when they were made, then by item.
fn oldest_first(mut marks: Vec<ReviewMark>) -> Vec<ReviewMark> {
    let item = |mark: &ReviewMark| {
        mark.url
            .as_ref()
            .map_or_else(String::new, ToString::to_string)
    };
    marks.sort_by_cached_key(|mark| (mark.created_at, item(mark)));
    marks
}

/// Mark `url` of the space `id`, or the space itself for none, ready at
/// `created_at`, replacing an earlier mark of it. A mark made again
/// journals again, as the kind journals only a record that changes.
pub(super) fn mark(
    tx: &Write<'_>,
    id: &SpaceId,
    url: Option<&ItemRef>,
    kind: Option<ItemKind>,
    created_at: UnixTime,
) -> Result<()> {
    let item = match (url, kind) {
        (Some(url), Some(kind)) => Some(MarkedItem {
            url: url.url().to_owned(),
            kind,
        }),
        (None, _) => None,
        (Some(url), None) => bail!("only an issue or a PR is marked ready, not {url}"),
    };
    let mark = StoredMark {
        space_id: id.clone(),
        item,
        created_at,
    };
    let state = tx.state();
    let kept = state.get::<ReviewKind>(&key(id, mark.url()));
    if kept.is_some_and(|kept| *kept == mark) {
        let review = mark.event();
        return shoal_store::journal::append(tx, id, SpaceEvent::ReviewReady { review });
    }
    tx.put(&ReviewWriter::new(), mark);
    Ok(())
}

/// Withdraw the marks of `urls` of the space `id`, the empty URL naming
/// the space's own mark.
pub(super) fn delete(tx: &Write<'_>, id: &SpaceId, urls: &[String]) {
    for url in urls {
        tx.remove(&ReviewWriter::new(), &key(id, Some(url.as_str())));
    }
}

#[cfg(test)]
mod tests;
