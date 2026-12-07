//! The titles of a space's assigned PRs, which lists and pickers show.
use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// An assigned PR's title, which goes with its space.
    pub(crate) TitleKind(StoredTitle) kind space_pr_titles {
        const REFERENCES: &'static [Reference<StoredTitle>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |title| Some(Key::new(title.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredTitle>] = &[BY_SPACE];

        fn key(title: &StoredTitle) -> Key {
            key(&title.space_id, &title.url)
        }

        fn space(title: &StoredTitle) -> Option<SpaceId> {
            Some(title.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = TitleWriter;
    samples = tests::titles();
}

/// The titles of each space.
const BY_SPACE: Index<StoredTitle> = Index {
    name: "by_space",
    key: |title| Some(Key::new(title.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredTitle {
    space_id: SpaceId,
    url: String,
    title: String,
}

/// The key of the title of the PR `url` the space `id` assigns.
fn key(id: &SpaceId, url: &str) -> Key {
    Key::of(&[id.as_str(), url])
}

/// Record `title` as the assigned PR `url`'s.
pub fn record(tx: &Write<'_>, id: &SpaceId, url: &str, title: &str) {
    let stored = StoredTitle {
        space_id: id.clone(),
        url: url.to_owned(),
        title: title.to_owned(),
    };
    tx.put(&TitleWriter::new(), stored);
}

/// Record `title`, which the forge reports for `url`, as its title when the
/// space assigns that PR.
pub fn refresh(tx: &Write<'_>, id: &SpaceId, url: &str, title: &str) {
    if super::watched_prs(&tx.state(), id)
        .iter()
        .any(|pr| pr.url() == url)
    {
        record(tx, id, url, title);
    }
}

/// Forget the titles of the PRs `urls`, which the space no longer assigns.
pub fn forget(tx: &Write<'_>, id: &SpaceId, urls: &[ItemRef]) {
    for url in urls {
        tx.remove(&TitleWriter::new(), &key(id, url.url()));
    }
}

/// The titles of the space's assigned PRs by URL.
pub fn of_space(state: &State, id: &SpaceId) -> HashMap<String, String> {
    (state.find::<TitleKind>(&BY_SPACE, &Key::new(id.as_str())))
        .map(|stored| (stored.url.clone(), stored.title.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
