//! The records of threads and their posts, beside the number core's record
//! gives each thread, which other schemas' records refer to.
use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::references::Mention;
use shoal_protocol::reviews::{ReviewId, Severity};
use shoal_protocol::subscriptions::changes::Affected;
use shoal_protocol::threads::{OutcomeKind, Sender, Side, ThreadKind};
use shoal_protocol::{space_names::SpaceName, threads::Resolution};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write, kind_ids};

use super::holds::Keeper;
use super::outcomes::{self, Details};
use super::post_columns::StoredAnswer;
use crate::ids;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A thread: who opened and holds it, its finding and its outcome. It
    /// goes with core's record of the thread's number.
    pub(crate) ThreadStateKind(StoredThread) kind thread_states {
        const REFERENCES: &'static [Reference<StoredThread>] = &[Reference::kind::<shoal_store::thread_numbers::ThreadNumberKind>(
            "thread",
            |thread| Some(Key::new(thread.id.to_string())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredThread>] =
            &[THREADS_BY_SPACE, BY_HOLDER, BY_OPENER, BY_REVIEW];

        fn key(thread: &StoredThread) -> Key {
            ids::key(thread.id)
        }

        fn space(thread: &StoredThread) -> Option<SpaceId> {
            Some(thread.space_id.clone())
        }

        fn affects(_state: &State, thread: &StoredThread) -> Vec<Affected> {
            thread.affects()
        }
    }
    schema = crate::SCHEMA;
    writer = ThreadWriter;
    samples = tests::records();
}

/// The threads numbered in each space.
pub(super) const THREADS_BY_SPACE: Index<StoredThread> = Index {
    name: "by_space",
    key: |thread| Some(Key::new(thread.space_id.as_str())),
};

/// The threads each party holds, space 0 for the user.
pub(super) const BY_HOLDER: Index<StoredThread> = Index {
    name: "by_holder",
    key: |thread| Some(Key::new(thread.holder_id.as_str())),
};

/// The threads each party opened, space 0 for the user.
pub(super) const BY_OPENER: Index<StoredThread> = Index {
    name: "by_opener",
    key: |thread| thread.opener_id.as_ref().map(|id| Key::new(id.as_str())),
};

/// The threads each review opened.
pub(super) const BY_REVIEW: Index<StoredThread> = Index {
    name: "by_review",
    key: |thread| {
        thread
            .review_id
            .map(|review| Key::new(review.0.to_string()))
    },
};

/// What a thread's record holds. The names and numbers of its holder and
/// opener are those they had when they took their role, which name a space
/// this machine no longer has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredThread {
    /// Core's row of the thread, which numbers it.
    pub(crate) id: i64,
    /// The space it is numbered in.
    pub(crate) space_id: SpaceId,
    pub(crate) kind: ThreadKind,
    pub(crate) name: String,
    pub(crate) created_at: UnixTime,
    pub(crate) opener: Sender,
    /// The space that opened it, space 0 for the user, none for Shoal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) opener_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) opener_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) opener_number: Option<SpaceNumber>,
    /// The space that holds it, space 0 for the user.
    pub(crate) holder_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) holder_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) holder_number: Option<SpaceNumber>,
    /// Whether it holds its posts, as a pending review's does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) severity: Option<Severity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) review_id: Option<ReviewId>,
    /// How it was settled, none while it is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resolution: Option<StoredResolution>,
    /// Whether a reviewer agent raised it as a finding, which its holder
    /// settles.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) reviewer: bool,
}

impl StoredThread {
    /// What a change of the thread affects: the thread, and the records of
    /// the spaces it is numbered in, that opened it and that hold it, whose
    /// state a thread that waits shows.
    fn affects(&self) -> Vec<Affected> {
        let spaces = [
            Some(&self.space_id),
            self.opener_id.as_ref(),
            Some(&self.holder_id),
        ];
        let spaces = spaces
            .into_iter()
            .flatten()
            .filter(|space| !space.is_root());
        let mut affected = vec![Affected::Thread(self.id)];
        affected.extend(spaces.cloned().map(Affected::Space));
        affected
    }
}

impl StoredThread {
    pub(crate) fn is_open(&self) -> bool {
        self.resolution.is_none()
    }

    /// The hold of the review whose finding it is. The review is of the
    /// workspace that holds the thread, or of the one it is numbered in
    /// where its reviewer reviews its own workspace for the user.
    pub(crate) fn review_keeper(&self) -> Option<Keeper> {
        let workspace = match self.holder_id.is_root() {
            true => &self.space_id,
            false => &self.holder_id,
        };
        Some(Keeper::Review {
            review_id: self.review_id?,
            workspace_id: workspace.clone(),
        })
    }

    /// The outcome kind it records, none while it is open.
    pub(super) fn outcome(&self) -> Option<OutcomeKind> {
        (self.resolution.as_ref()).map(|resolution| resolution.outcome)
    }

    /// Whether the space `id` holds it or opened it.
    pub(super) fn involves(&self, id: &SpaceId) -> bool {
        self.holder_id == *id || self.opener_id.as_ref() == Some(id)
    }
}

/// How a thread was settled, as its record keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredResolution {
    pub(crate) outcome: OutcomeKind,
    #[serde(default, skip_serializing_if = "Details::is_empty")]
    pub(crate) details: Details,
    pub(crate) by: Sender,
    /// The space that resolved it, space 0 for the user, none for Shoal's
    /// own resolutions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resolver_id: Option<SpaceId>,
    pub(crate) resolved_at: UnixTime,
}

impl StoredResolution {
    /// `resolution` as a record keeps it, its resolver as `resolver_id`.
    pub(super) fn of(resolution: &Resolution, resolver_id: Option<SpaceId>) -> Self {
        let (outcome, details) = outcomes::split(&resolution.outcome);
        Self {
            outcome,
            details,
            by: resolution.by,
            resolver_id,
            resolved_at: resolution.resolved_at,
        }
    }

    /// The resolution this keeps.
    pub(super) fn resolution(&self) -> Result<Resolution> {
        Ok(Resolution {
            outcome: outcomes::outcome(self.outcome, self.details.clone())?,
            by: self.by,
            by_space: self.resolver_id.clone().and_then(SpaceId::unless_root),
            resolved_at: self.resolved_at,
        })
    }
}

shoal_store::stored_record! {
    /// A post of a thread, which goes with the thread.
    pub(crate) PostKind(StoredPost) kind thread_posts {
        const REFERENCES: &'static [Reference<StoredPost>] = &[Reference::kind::<ThreadStateKind>(
            "thread",
            |post| Some(ids::key(post.thread_id)),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredPost>] = &[POSTS_BY_THREAD, BY_SENDER, BY_ALERT];

        fn key(post: &StoredPost) -> Key {
            ids::key(post.id)
        }

        fn affects(state: &State, post: &StoredPost) -> Vec<Affected> {
            affected_by_thread(state, post.thread_id)
        }
    }
    schema = crate::SCHEMA;
    writer = PostWriter;
    samples = tests::posts();
}

/// The posts of each thread.
pub(super) const POSTS_BY_THREAD: Index<StoredPost> = Index {
    name: "by_thread",
    key: |post| Some(ids::key(post.thread_id)),
};

/// The posts each party sent, space 0 for the user.
pub(super) const BY_SENDER: Index<StoredPost> = Index {
    name: "by_sender",
    key: |post| post.sender_id.as_ref().map(|id| Key::new(id.as_str())),
};

/// The posts each alert carried.
pub(super) const BY_ALERT: Index<StoredPost> = Index {
    name: "by_alert",
    key: |post| post.alert_id.map(|alert| Key::new(alert.to_string())),
};

/// What a post's record holds. The names and numbers of its sender and of
/// the space a forward passed its thread to are those they had then, which
/// name a space this machine no longer has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPost {
    pub(crate) id: i64,
    pub(crate) thread_id: i64,
    /// Its number in the thread, from 1.
    pub(crate) number: u32,
    pub(crate) created_at: UnixTime,
    /// The side it was sent from, none for a participant's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) side: Option<Side>,
    pub(crate) sender: Sender,
    /// The space that sent it, space 0 for the user, none for Shoal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sender_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sender_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sender_number: Option<SpaceNumber>,
    pub(crate) text: String,
    /// The entities its text references, as they stood when it was
    /// written, by their whole selectors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) mentions: Vec<Mention>,
    /// The surface it offers: an A2UI `createSurface` message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ui: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) answer: Option<StoredAnswer>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) in_chat: bool,
    /// Whether it passed the thread on, to `forwarded_to`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) forwards: bool,
    /// The space a forward passed the thread to, space 0 for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) forwarded_to: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) forwarded_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) forwarded_number: Option<SpaceNumber>,
    /// The parties it brought into the thread as participants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) invited: Vec<StoredParty>,
    /// The alert that carried it, and its place among the alerts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) alert_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) alert_seq: Option<i64>,
}

/// A party a post names: its space, space 0 for the user, with the name
/// and number it had then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredParty {
    pub(crate) id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) number: Option<SpaceNumber>,
}

shoal_store::stored_record! {
    /// A space that held a thread, which it posts on the holder's side of
    /// still.
    pub(crate) HolderKind(StoredHolder) kind thread_holders {
        const REFERENCES: &'static [Reference<StoredHolder>] = &[Reference::kind::<ThreadStateKind>(
            "thread",
            |holder| Some(ids::key(holder.thread_id)),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredHolder>] = &[HOLDERS_BY_THREAD];

        fn key(holder: &StoredHolder) -> Key {
            Key::of(&[&holder.thread_id.to_string(), holder.space_id.as_str()])
        }

        fn affects(state: &State, holder: &StoredHolder) -> Vec<Affected> {
            affected_by_thread(state, holder.thread_id)
        }
    }
    schema = crate::SCHEMA;
    writer = HolderWriter;
    samples = vec![StoredHolder { thread_id: 1, space_id: "work".into() }];
}

/// The spaces that held each thread.
const HOLDERS_BY_THREAD: Index<StoredHolder> = Index {
    name: "by_thread",
    key: |holder| Some(ids::key(holder.thread_id)),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHolder {
    thread_id: i64,
    space_id: SpaceId,
}

shoal_store::stored_record! {
    /// A space that linked a thread, whose posts reach it. It goes with
    /// the space and the thread.
    pub(crate) LinkKind(StoredLink) kind thread_links {
        const REFERENCES: &'static [Reference<StoredLink>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |link| Some(Key::new(link.space_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<ThreadStateKind>(
                "thread",
                |link| Some(ids::key(link.thread_id)),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredLink>] = &[LINKS_BY_THREAD];

        fn key(link: &StoredLink) -> Key {
            link_key(&link.space_id, link.thread_id)
        }

        fn space(link: &StoredLink) -> Option<SpaceId> {
            Some(link.space_id.clone())
        }

        fn affects(_state: &State, link: &StoredLink) -> Vec<Affected> {
            vec![Affected::Space(link.space_id.clone()), Affected::Thread(link.thread_id)]
        }
    }
    schema = crate::SCHEMA;
    writer = LinkWriter;
    samples = vec![StoredLink { space_id: "work".into(), thread_id: 1 }];
}

/// The spaces that linked each thread.
const LINKS_BY_THREAD: Index<StoredLink> = Index {
    name: "by_thread",
    key: |link| Some(ids::key(link.thread_id)),
};

fn link_key(space: &SpaceId, thread: i64) -> Key {
    Key::of(&[space.as_str(), &thread.to_string()])
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredLink {
    space_id: SpaceId,
    thread_id: i64,
}

/// The record of the thread `id`.
pub(crate) fn get(state: &State, id: i64) -> Option<&StoredThread> {
    state.get::<ThreadStateKind>(&ids::key(id))
}

/// The record of the thread `id`, which the caller read before.
pub(super) fn read(state: &State, id: i64) -> Result<StoredThread> {
    get(state, id)
        .cloned()
        .context("the thread was deleted meanwhile")
}

/// Every thread, oldest first.
pub(super) fn all(state: &State) -> impl Iterator<Item = &StoredThread> {
    state.all::<ThreadStateKind>()
}

/// The threads `index` maps `key` to, oldest first.
pub(super) fn find<'a>(
    state: &'a State,
    index: &Index<StoredThread>,
    key: &Key,
) -> impl Iterator<Item = &'a StoredThread> + use<'a> {
    state.find::<ThreadStateKind>(index, key)
}

/// The record IDs of the threads the review `review` opened, its
/// findings.
pub fn of_review(state: &State, review: ReviewId) -> Vec<i64> {
    let found = find(state, &BY_REVIEW, &Key::new(review.0.to_string()));
    found.map(|thread| thread.id).collect()
}

/// Have the thread keep `thread` as its record.
pub(super) fn put(tx: &Write<'_>, thread: StoredThread) {
    tx.put(&ThreadWriter::new(), thread);
}

/// The record of the post `id`.
pub(super) fn post(state: &State, id: i64) -> Result<StoredPost> {
    (state.get::<PostKind>(&ids::key(id)))
        .cloned()
        .context("the post was deleted meanwhile")
}

/// The posts of the thread `thread`, oldest first.
/// The thread of the post `post`, while it lasts.
pub(crate) fn thread_of_post(state: &State, post: i64) -> Option<i64> {
    state
        .get::<PostKind>(&ids::key(post))
        .map(|post| post.thread_id)
}

/// What a change of a record of the post `post` affects, as
/// [`affected_by_thread`] says of its thread.
pub(crate) fn affected_by_post(state: &State, post: i64) -> Vec<Affected> {
    let thread = thread_of_post(state, post);
    thread.map_or_else(Vec::new, |thread| affected_by_thread(state, thread))
}

/// What a change of a record of the thread `id` affects: the thread, and
/// the records of the spaces whose state a thread that waits shows.
pub(crate) fn affected_by_thread(state: &State, id: i64) -> Vec<Affected> {
    match get(state, id) {
        Some(thread) => thread.affects(),
        None => vec![Affected::Thread(id)],
    }
}

pub(super) fn posts(state: &State, thread: i64) -> Vec<&StoredPost> {
    state
        .find::<PostKind>(&POSTS_BY_THREAD, &ids::key(thread))
        .collect()
}

/// The posts `index` maps `key` to, oldest first.
pub(super) fn find_posts<'a>(
    state: &'a State,
    index: &Index<StoredPost>,
    key: &Key,
) -> impl Iterator<Item = &'a StoredPost> + use<'a> {
    state.find::<PostKind>(index, key)
}

/// The number of the thread `thread`'s next post, after its highest.
pub(super) fn next_post_number(state: &State, thread: i64) -> u32 {
    let highest = posts(state, thread).iter().map(|post| post.number).max();
    highest.unwrap_or(0) + 1
}

/// The ID of a new post, which no post took before.
pub(super) fn next_post_id(tx: &Write<'_>) -> i64 {
    kind_ids::next(tx, &PostWriter::new())
}

/// Have the post keep `post` as its record.
pub(super) fn put_post(tx: &Write<'_>, post: StoredPost) {
    tx.put(&PostWriter::new(), post);
}

/// Delete the post `id`.
pub(super) fn remove_post(tx: &Write<'_>, id: i64) -> bool {
    tx.remove(&PostWriter::new(), &ids::key(id))
}

/// The spaces that held the thread `thread`.
pub(super) fn holders(state: &State, thread: i64) -> Vec<SpaceId> {
    (state.find::<HolderKind>(&HOLDERS_BY_THREAD, &ids::key(thread)))
        .map(|holder| holder.space_id.clone())
        .collect()
}

/// Record that the space `space` held the thread `thread`.
pub(super) fn add_holder(tx: &Write<'_>, thread: i64, space: &SpaceId) {
    let holder = StoredHolder {
        thread_id: thread,
        space_id: space.clone(),
    };
    tx.put(&HolderWriter::new(), holder);
}

/// The spaces that linked the thread `thread`.
pub(super) fn linkers(state: &State, thread: i64) -> Vec<SpaceId> {
    (state.find::<LinkKind>(&LINKS_BY_THREAD, &ids::key(thread)))
        .map(|link| link.space_id.clone())
        .collect()
}

/// Link the thread `thread` for the space `space`, or unlink it; whether
/// that changed anything.
pub(super) fn set_link(tx: &Write<'_>, space: &SpaceId, thread: i64, linked: bool) -> bool {
    let key = link_key(space, thread);
    let was = tx.state().get::<LinkKind>(&key).is_some();
    match (was, linked) {
        (false, true) => {
            let link = StoredLink {
                space_id: space.clone(),
                thread_id: thread,
            };
            tx.put(&LinkWriter::new(), link);
            true
        }
        (true, false) => tx.remove(&LinkWriter::new(), &key),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
