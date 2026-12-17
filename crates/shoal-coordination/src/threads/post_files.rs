use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::files::SentFile;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::stored::PostKind;
use crate::ids;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// The file's record may go first, as after `shoal files rm`.
    pub(crate) PostFileKind(StoredPostFile) kind thread_post_files {
        const REFERENCES: &'static [Reference<StoredPostFile>] = &[Reference::kind::<PostKind>(
            "post",
            |file| Some(ids::key(file.post_id)),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredPostFile>] = &[BY_POST, BY_FILE];

        fn key(file: &StoredPostFile) -> Key {
            key(file.post_id, file.position)
        }

        fn affects(state: &State, file: &StoredPostFile) -> Vec<Affected> {
            crate::threads::affected_by_post(state, file.post_id)
        }
    }
    schema = crate::SCHEMA;
    writer = PostFileWriter;
    samples = vec![StoredPostFile { post_id: 1, position: 0, file_id: 4 }];
}

const BY_POST: Index<StoredPostFile> = Index {
    name: "by_post",
    key: |file| Some(ids::key(file.post_id)),
};

const BY_FILE: Index<StoredPostFile> = Index {
    name: "by_file",
    key: |file| Some(Key::new(file.file_id.to_string())),
};

fn key(post: i64, position: u32) -> Key {
    Key::of(&[&post.to_string(), &format!("{position:010}")])
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPostFile {
    post_id: i64,
    position: u32,
    file_id: i64,
}

pub(super) fn of_posts(state: &State, posts: &[i64]) -> HashMap<i64, Vec<SentFile>> {
    let mut by_post: HashMap<i64, Vec<SentFile>> = HashMap::new();
    for post in posts {
        for id in ids(state, *post) {
            if let Some(file) = shoal_store::space_files::file(state, id) {
                by_post.entry(*post).or_default().push(file.sent());
            }
        }
    }
    by_post
}

/// Includes files whose record is gone.
pub(super) fn ids(state: &State, post: i64) -> Vec<i64> {
    (state.find::<PostFileKind>(&BY_POST, &ids::key(post)))
        .map(|file| file.file_id)
        .collect()
}

pub(super) fn set(tx: &Write<'_>, post: i64, files: &[i64]) {
    let state = tx.state();
    for named in state.find::<PostFileKind>(&BY_POST, &ids::key(post)) {
        tx.remove(&PostFileWriter::new(), &key(post, named.position));
    }
    for (position, file) in (0..).zip(files) {
        let named = StoredPostFile {
            post_id: post,
            position,
            file_id: *file,
        };
        tx.put(&PostFileWriter::new(), named);
    }
}

pub(super) fn posts_sending(state: &State, file: i64) -> Vec<i64> {
    let sending = state.find::<PostFileKind>(&BY_FILE, &Key::new(file.to_string()));
    let posts: std::collections::BTreeSet<i64> = sending.map(|named| named.post_id).collect();
    posts.into_iter().collect()
}

#[cfg(test)]
mod tests;
