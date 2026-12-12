//! The edits posts point at, by the entry that holds each and its number.
use std::collections::HashMap;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::edits::EditDiff;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, Read, State, Write, log::Sequence};

use super::{Names, index, loading};
use crate::threads::PostKind;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// A post's pointer at an edit, which goes with the post and keeps the
    /// entry that holds the edit.
    pub(crate) PointerKind(Pointer) kind thread_post_edits {
        const REFERENCES: &'static [Reference<Pointer>] = &[
            Reference::kind::<PostKind>(
                "post",
                |pointer| Some(crate::ids::key(pointer.post_id)),
                OnRemove::Cascade,
            ),
            Reference::kind::<index::EntryKind>(
                "entry",
                |pointer| Some(index::key(pointer.sequence)),
                OnRemove::Refuse,
            ),
        ];
        const INDEXES: &'static [Index<Pointer>] = &[BY_POST, BY_ENTRY];

        fn key(pointer: &Pointer) -> Key {
            Key::of(&[
                &pointer.post_id.to_string(),
                &pointer.sequence.to_string(),
                &pointer.number.to_string(),
            ])
        }

        fn affects(state: &State, pointer: &Pointer) -> Vec<Affected> {
            crate::threads::affected_by_post(state, pointer.post_id)
        }
    }
    schema = crate::SCHEMA;
    writer = PointerWriter;
    samples = vec![Pointer { post_id: 1, sequence: Sequence::new(1), number: 2 }];
}

/// The pointers of each post.
const BY_POST: Index<Pointer> = Index {
    name: "by_post",
    key: |pointer| Some(crate::ids::key(pointer.post_id)),
};

/// The pointers at the edits of each entry.
const BY_ENTRY: Index<Pointer> = Index {
    name: "by_entry",
    key: |pointer| Some(index::key(pointer.sequence)),
};

/// The edit `number` of the entry `sequence`, which the post `post_id`
/// points at.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Pointer {
    post_id: i64,
    sequence: Sequence,
    number: u32,
}

/// Record that the post `post` points at the edits `named` names.
pub fn point(tx: &Write<'_>, post: i64, named: &[(SpaceId, u32)]) -> Result<()> {
    for edit in super::named(&tx.read(), named)? {
        let pointer = Pointer {
            post_id: post,
            sequence: edit.sequence,
            number: edit.number,
        };
        tx.put(&PointerWriter::new(), pointer);
    }
    Ok(())
}

/// Whether a post points at an edit of the entry `sequence`.
pub(super) fn points_at(state: &State, sequence: Sequence) -> bool {
    (state.find::<PointerKind>(&BY_ENTRY, &index::key(sequence)))
        .next()
        .is_some()
}

/// The edits each of the posts `posts` points at, by post, with their
/// lines up to a snippet's length.
pub(crate) fn of_posts(
    read: &Read<'_>,
    posts: &[i64],
    bodies: &mut dyn super::Bodies,
) -> Result<HashMap<i64, Vec<EditDiff>>> {
    let pointed = pointed(read.state(), posts);
    let mut sequences: Vec<Sequence> = pointed.iter().map(|(_, sequence, _)| *sequence).collect();
    sequences.sort_unstable();
    sequences.dedup();
    let edits = loading::load_with(read, index::at(read.state(), &sequences), bodies)?;
    let mut names = Names::new(read);
    let mut by_post: HashMap<i64, Vec<EditDiff>> = HashMap::new();
    for (post, sequence, number) in pointed {
        let found = (edits.iter()).find(|edit| edit.sequence == sequence && edit.number == number);
        if let Some(edit) = found {
            let diff = edit.diff(&mut names)?.cut_to_snippet();
            by_post.entry(post).or_default().push(diff);
        }
    }
    Ok(by_post)
}

/// What each of the posts `posts` points at, as its post, entry and
/// number, in the order the edits were recorded.
fn pointed(state: &State, posts: &[i64]) -> Vec<(i64, Sequence, u32)> {
    let mut found: Vec<(i64, Sequence, u32)> = (posts.iter())
        .flat_map(|post| state.find::<PointerKind>(&BY_POST, &crate::ids::key(*post)))
        .map(|pointer| (pointer.post_id, pointer.sequence, pointer.number))
        .collect();
    found.sort_by_key(|(_, sequence, number)| (*sequence, *number));
    found
}

/// What a change of the state of the edit `number` of the space `space`
/// affects: the thread its entry recorded it for, and the threads whose
/// posts point at it, which each show it.
pub(super) fn affected_by_edit(state: &State, space: &SpaceId, number: u32) -> Vec<Affected> {
    let Some(entry) = index::holding(state, space, number) else {
        return Vec::new();
    };
    let pointers = state.find::<PointerKind>(&BY_ENTRY, &index::key(entry.sequence));
    let pointing = pointers.filter(|pointer| pointer.number == number);
    let mut affected: Vec<Affected> = (pointing.map(|pointer| pointer.post_id))
        .flat_map(|post| crate::threads::affected_by_post(state, post))
        .collect();
    affected.extend(entry.thread.map(Affected::Thread));
    affected
}
