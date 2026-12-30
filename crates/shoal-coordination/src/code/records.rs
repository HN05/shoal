use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    code::{CodeAt, CodeRef, CodeState, Lines},
    space_names::SpaceName,
};
use shoal_refs::CommitId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, Read, State, Write, kind_ids};

use super::NewCode;
use crate::ids;
use crate::threads::PostKind;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    pub(crate) CodeKind(StoredCode) kind thread_code {
        const REFERENCES: &'static [Reference<StoredCode>] = &[
            Reference::kind::<PostKind>(
                "post",
                |code| Some(ids::key(code.post_id)),
                OnRemove::Cascade,
            ),
            Reference::kind::<RepositoryKind>(
                "repository",
                |code| Some(Key::new(code.repository_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredCode>] = &[BY_POST, BY_SPACE, BY_REPOSITORY];

        fn key(code: &StoredCode) -> Key {
            ids::key(code.id)
        }

        fn space(code: &StoredCode) -> Option<SpaceId> {
            Some(code.space_id.clone())
        }

        fn affects(state: &State, code: &StoredCode) -> Vec<Affected> {
            crate::threads::affected_by_post(state, code.post_id)
        }
    }
    schema = crate::SCHEMA;
    writer = CodeWriter;
    samples = tests::records();
}

const BY_POST: Index<StoredCode> = Index {
    name: "by_post",
    key: |code| Some(ids::key(code.post_id)),
};

const BY_SPACE: Index<StoredCode> = Index {
    name: "by_space",
    key: |code| Some(Key::new(code.space_id.as_str())),
};

const BY_REPOSITORY: Index<StoredCode> = Index {
    name: "by_repository",
    key: |code| Some(Key::new(code.repository_id.as_str())),
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCode {
    pub(super) id: i64,
    pub(super) post_id: i64,
    pub(super) space_id: SpaceId,
    pub(super) repository_id: RepositoryId,
    pub(super) space_name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) commit: Option<CommitId>,
    pub(super) path: String,
    /// None for a whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lines: Option<Lines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) snippet: Option<String>,
    pub(super) latest_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) latest_lines: Option<Lines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) latest_blob: Option<String>,
    pub(super) state: CodeState,
}

impl StoredCode {
    pub(crate) fn repository(&self) -> &RepositoryId {
        &self.repository_id
    }

    fn code_ref(&self, db: &Read<'_>) -> Result<CodeRef> {
        let mut space = crate::threads::thread_space(db, &self.space_id)?;
        space.name = space.name.or_else(|| Some(self.space_name.clone()));
        Ok(CodeRef {
            id: self.id,
            space,
            commit: self.commit.clone(),
            original: CodeAt {
                path: self.path.clone(),
                lines: self.lines,
                blob: self.blob.clone(),
            },
            snippet: self.snippet.clone(),
            latest: CodeAt {
                path: self.latest_path.clone(),
                lines: self.latest_lines,
                blob: self.latest_blob.clone(),
            },
            state: self.state,
        })
    }
}

pub(crate) fn of_posts(read: &Read<'_>, posts: &[i64]) -> Result<HashMap<i64, Vec<CodeRef>>> {
    let mut by_post: HashMap<i64, Vec<CodeRef>> = HashMap::new();
    for post in posts {
        for code in read.state().find::<CodeKind>(&BY_POST, &ids::key(*post)) {
            by_post.entry(*post).or_default().push(code.code_ref(read)?);
        }
    }
    Ok(by_post)
}

pub(crate) fn insert(tx: &Write<'_>, post: i64, new: &NewCode) {
    let code = StoredCode {
        id: kind_ids::next(tx, &CodeWriter::new()),
        post_id: post,
        space_id: new.space_id.clone(),
        repository_id: new.repository_id.clone(),
        space_name: new.space_name.clone(),
        commit: new.commit.clone(),
        path: new.at.path.clone(),
        lines: new.at.lines,
        blob: new.at.blob.clone(),
        snippet: new.snippet.clone(),
        latest_path: new.at.path.clone(),
        latest_lines: new.at.lines,
        latest_blob: new.at.blob.clone(),
        state: CodeState::Unchanged,
    };
    tx.put(&CodeWriter::new(), code);
}

pub(crate) fn of_post(state: &State, post: i64) -> Vec<StoredCode> {
    (state.find::<CodeKind>(&BY_POST, &ids::key(post)))
        .cloned()
        .collect()
}

/// `code` as another machine kept it, for the post `post` and the
/// repository `repository` here.
pub(crate) fn put_carried(tx: &Write<'_>, post: i64, code: StoredCode, repository: RepositoryId) {
    let carried = StoredCode {
        id: kind_ids::next(tx, &CodeWriter::new()),
        post_id: post,
        repository_id: repository,
        ..code
    };
    tx.put(&CodeWriter::new(), carried);
}

pub(super) fn follow(
    tx: &Write<'_>,
    id: i64,
    from: &CodeAt,
    latest: &CodeAt,
    state: CodeState,
) -> Result<bool> {
    let Some(recorded) = tx.state().get::<CodeKind>(&ids::key(id)).cloned() else {
        return Ok(false);
    };
    if !followed_from(&recorded.latest_path, recorded.latest_blob.as_ref(), from) {
        return Ok(false);
    }
    let followed = StoredCode {
        latest_path: latest.path.clone(),
        latest_lines: latest.lines,
        latest_blob: latest.blob.clone(),
        state,
        ..recorded
    };
    tx.put(&CodeWriter::new(), followed);
    Ok(true)
}

pub(super) fn kept(state: &State, space: &SpaceId) -> Vec<String> {
    let references = (state.find::<CodeKind>(&BY_SPACE, &Key::new(space.as_str())))
        .cloned()
        .collect();
    let edits = crate::edits::records::kept_blobs(state, space);
    versions(references, edits)
}

fn versions(references: Vec<StoredCode>, edits: Vec<String>) -> Vec<String> {
    let kept = (references.into_iter())
        .flat_map(|code| [code.blob, code.latest_blob])
        .flatten()
        .chain(edits);
    kept.collect::<BTreeSet<_>>().into_iter().collect()
}

pub(super) fn spaces_in(state: &State, repository: &RepositoryId) -> Vec<SpaceId> {
    let mut spaces: BTreeSet<SpaceId> = (state
        .find::<CodeKind>(&BY_REPOSITORY, &Key::new(repository.as_str())))
    .map(|code| code.space_id.clone())
    .collect();
    spaces.extend(crate::edits::records::spaces_in(state, repository));
    spaces.into_iter().collect()
}

/// Following on from `from` must lose no move made meanwhile.
pub(crate) fn followed_from(path: &str, blob: Option<&String>, from: &CodeAt) -> bool {
    path == from.path && blob == from.blob.as_ref()
}

#[cfg(test)]
mod tests;
