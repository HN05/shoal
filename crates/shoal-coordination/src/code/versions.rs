//! Each space's ref in its repository holds exactly the versions its
//! references keep, and goes with the last of them.
use crate::{Coordination, daemon::Daemon};
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::State;

use super::records;
use crate::{git, model::Repository};

impl Coordination {
    /// A failure leaves the versions to the next expiry pass, which writes
    /// the refs again.
    pub async fn keep_code_versions(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        spaces: impl IntoIterator<Item = SpaceId>,
    ) {
        let kept = async {
            let repo = daemon
                .repositories()
                .repository(repository.clone().into())
                .await?;
            let _refs = self.gates.lock_checkpoints().await;
            for space in spaces {
                self.keep_versions_of(&repo, &space).await?;
            }
            anyhow::Ok(())
        };
        if let Err(error) = kept.await {
            crate::log!("versions of referenced code not kept: {error:#}");
        }
    }

    /// The caller holds the checkpoints gate, which orders refs against
    /// expiry.
    async fn keep_versions_of(&self, repo: &Repository, space: &SpaceId) -> Result<bool> {
        let reference = git::code_versions::reference(space.as_str());
        let id = space.clone();
        let blobs = records::kept(&self.store.state(), &id);
        git::code_versions::keep(&repo.path, &reference, &blobs).await
    }

    /// The caller holds the checkpoints gate. Returns whether a ref changed,
    /// which leaves versions to prune.
    pub async fn expire_code_versions(&self, repo: &Repository) -> Result<bool> {
        let repository = repo.id.clone();
        let kept = git::code_versions::kept_by_space(&repo.path).await?;
        let mut changed = false;
        for space in outdated(&self.store.state(), &repository, &kept) {
            changed |= self.keep_versions_of(repo, &space).await?;
        }
        Ok(changed)
    }
}

/// The spaces whose refs, which keep `kept`, differ from what their records
/// keep.
fn outdated(
    state: &State,
    repository: &RepositoryId,
    kept: &BTreeMap<String, Vec<String>>,
) -> Vec<SpaceId> {
    let recorded = records::spaces_in(state, repository);
    let mut spaces: BTreeSet<String> = recorded.iter().map(|space| space.to_string()).collect();
    spaces.extend(kept.keys().cloned());
    (spaces.into_iter())
        .filter_map(|space| {
            let held = kept.get(&space).map_or(&[][..], Vec::as_slice);
            let id = SpaceId::from(space);
            (records::kept(state, &id) != held).then_some(id)
        })
        .collect()
}
