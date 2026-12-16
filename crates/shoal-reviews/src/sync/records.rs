//! The links of published findings to the forge threads their line
//! comments started.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State};

use crate::forge::{items::reference::ItemRef, numbers::CommentId};
use crate::reviews::ReviewId;
use crate::store::records::{ReviewKind, review_key};

shoal_store::stored_record! {
    /// A published finding's link to its forge thread, with what sync
    /// carried between them, which goes with the finding's review.
    pub(crate) LinkKind(StoredLink) kind finding_links {
        const REFERENCES: &'static [Reference<StoredLink>] = &[Reference::kind::<ReviewKind>("review",
            |link| Some(review_key(link.review)),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredLink>] = &[BY_PULL];

        fn key(link: &StoredLink) -> Key {
            link_key(link.thread)
        }

        fn space(link: &StoredLink) -> Option<SpaceId> {
            Some(link.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = LinkWriter;
    samples = tests::links();
}

/// The links of each PR's forge threads.
pub(super) const BY_PULL: Index<StoredLink> = Index {
    name: "by_pull",
    key: |link| Some(Key::new(link.pull.to_string())),
};

pub(super) fn link_key(thread: i64) -> Key {
    Key::new(thread.to_string())
}

/// What a link's record keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredLink {
    /// The finding's thread.
    pub thread: i64,
    pub review: ReviewId,
    pub workspace_id: SpaceId,
    pub pull: ItemRef,
    pub forge: ForgeThread,
    /// The numbers of the finding's posts both sides hold.
    pub carried: Vec<u32>,
    /// The forge comments sync posted in the finding.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imported: Vec<CommentId>,
    /// Whether the forge thread is resolved, as sync last saw or left it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolved: bool,
}

/// The forge thread a finding links to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ForgeThread {
    /// Publishing posted the finding as this line comment, whose thread a
    /// pass has yet to find among the agent account's comments.
    Pending {
        path: String,
        line: u64,
        body: String,
    },
    /// The thread whose first comment is `comment`.
    Found { comment: CommentId },
}

impl ForgeThread {
    pub(crate) fn comment(&self) -> Option<CommentId> {
        match self {
            Self::Pending { .. } => None,
            Self::Found { comment } => Some(*comment),
        }
    }
}

/// The links of the forge threads of `pull`.
pub(crate) fn of_pull(state: &State, pull: &ItemRef) -> Vec<StoredLink> {
    let key = Key::new(pull.to_string());
    state.find::<LinkKind>(&BY_PULL, &key).cloned().collect()
}

#[cfg(test)]
mod tests;
