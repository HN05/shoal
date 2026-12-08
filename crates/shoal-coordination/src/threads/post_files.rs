//! The files a thread's post sent, by their records, in the order the post
//! sent them.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::OptionalExtension as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::files::SentFile;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, Read, State, Write};

use super::stored::PostKind;
use crate::ids;

shoal_store::stored_record! {
    /// A file a post sent, which goes with the post. The file's record may
    /// go first, as after `shoal files rm`.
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
    }
    schema = crate::SCHEMA;
    writer = PostFileWriter;
    samples = vec![StoredPostFile { post_id: 1, position: 0, file_id: 4 }];
}

/// The files each post sent.
const BY_POST: Index<StoredPostFile> = Index {
    name: "by_post",
    key: |file| Some(ids::key(file.post_id)),
};

/// The posts that sent each file.
const BY_FILE: Index<StoredPostFile> = Index {
    name: "by_file",
    key: |file| Some(Key::new(file.file_id.to_string())),
};

fn key(post: i64, position: u32) -> Key {
    Key::of(&[&post.to_string(), &format!("{position:010}")])
}

/// The file whose record is `file_id`, which the post `post_id` sent at
/// `position`.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPostFile {
    post_id: i64,
    position: u32,
    file_id: i64,
}

/// The files the posts `posts` sent, by post, each post's in order. A file
/// whose record is gone, as after `shoal files rm`, drops out.
pub(super) fn of_posts(read: &Read<'_>, posts: &[i64]) -> Result<HashMap<i64, Vec<SentFile>>> {
    let mut statement =
        read.prepare_cached("SELECT id,space_id,path,record FROM space_files WHERE id=?1")?;
    let mut by_post: HashMap<i64, Vec<SentFile>> = HashMap::new();
    for post in posts {
        for id in ids(read.state(), *post) {
            let file = statement
                .query_row([id], shoal_store::space_files::sent_file)
                .optional()?;
            if let Some(file) = file {
                by_post.entry(*post).or_default().push(file);
            }
        }
    }
    Ok(by_post)
}

/// The record IDs of the files the post `post` sent, in order, those whose
/// record is gone included.
pub(super) fn ids(state: &State, post: i64) -> Vec<i64> {
    (state.find::<PostFileKind>(&BY_POST, &ids::key(post)))
        .map(|file| file.file_id)
        .collect()
}

/// Have the post `post` name the files whose records are `files`, in that
/// order, in place of those it named.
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

/// The posts that sent the file whose record is `file`.
pub(super) fn posts_sending(state: &State, file: i64) -> Vec<i64> {
    let sending = state.find::<PostFileKind>(&BY_FILE, &Key::new(file.to_string()));
    let posts: std::collections::BTreeSet<i64> = sending.map(|named| named.post_id).collect();
    posts.into_iter().collect()
}

#[cfg(test)]
mod tests;
