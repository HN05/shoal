//! The `--base` of a start that left its worktree to its agent, which the
//! worktree the space adds builds on unless it names another.
use crate::Spaces;
use crate::workspace::base_space::{BaseBranch, NamedBase};
use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::model::Repository;

shoal_store::stored_record! {
    pub(crate) StartBaseKind(StoredStartBase) kind start_bases {
        const REFERENCES: &'static [Reference<StoredStartBase>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |start| Some(Key::new(start.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(start: &StoredStartBase) -> Key {
            Key::new(start.space_id.as_str())
        }

        fn space(start: &StoredStartBase) -> Option<SpaceId> {
            Some(start.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = StartBaseWriter;
    samples = tests::start_bases();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredStartBase {
    space_id: SpaceId,
    /// A Git ref, or the ID of a space.
    base: String,
}

pub(crate) fn of(state: &State, id: &SpaceId) -> Option<String> {
    let start = state.get::<StartBaseKind>(&Key::new(id.as_str()))?;
    Some(start.base.clone())
}

pub(crate) fn record(db: &Write<'_>, id: &SpaceId, base: String) {
    let space_id = id.clone();
    db.put(&StartBaseWriter::new(), StoredStartBase { space_id, base });
}

impl Spaces {
    /// `base` as a start records it: a space by its ID, which outlives its
    /// number. A base that blockers may still make goes unchecked.
    pub(crate) async fn start_base(
        &self,
        repo: &Repository,
        base: &str,
        awaited: bool,
    ) -> Result<String> {
        match self.named_base(&repo.id, base).await? {
            NamedBase::Space(space) => Ok(space.to_string()),
            NamedBase::Ref(base) => {
                if !awaited {
                    crate::workspace::creation::check_unsettled_base(repo, &base).await?;
                }
                Ok(base)
            }
        }
    }

    /// Whether `base` names a space that has no branch to build on yet.
    pub(crate) async fn awaits_base(&self, repo: &Repository, base: Option<&str>) -> Result<bool> {
        let Some(base) = base else {
            return Ok(false);
        };
        Ok(match self.named_base(&repo.id, base).await? {
            NamedBase::Ref(_) => false,
            NamedBase::Space(space) => {
                matches!(self.base_branch_of(&space).await?, BaseBranch::Waiting(_))
            }
        })
    }

    /// The base the start of `id` recorded, once a worktree can build on it.
    pub(crate) async fn recorded_base(
        &self,
        repo: &Repository,
        id: &SpaceId,
    ) -> Result<Option<String>> {
        let Some(base) = of(&self.store.state(), id) else {
            return Ok(None);
        };
        self.ensure_builds_on(&repo.id, repo, &base)
            .await
            .context("this space was started with --base; pass --base to build on another")?;
        Ok(Some(base))
    }

    async fn ensure_builds_on(
        &self,
        repository: &RepositoryId,
        repo: &Repository,
        base: &str,
    ) -> Result<()> {
        match self.named_base(repository, base).await? {
            NamedBase::Ref(base) => {
                crate::workspace::creation::check_unsettled_base(repo, &base).await
            }
            NamedBase::Space(space) => match self.base_branch_of(&space).await? {
                BaseBranch::Ready(_) => Ok(()),
                BaseBranch::Waiting(name) => bail!(
                    "base space {name} has no branch yet; run `shoal worktree add` again once it has one"
                ),
                BaseBranch::Gone => bail!("base space {space} is gone"),
            },
        }
    }
}

#[cfg(test)]
mod tests;
