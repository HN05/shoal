use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::{
    git::{self, default_branch::DefaultBranchLookup},
    model::Repository,
    transfer::{self, Manifest, PackagedSpace},
};

pub(super) async fn deliver_all(
    repos: &[Repository],
    manifest: &mut Manifest,
) -> Result<Vec<Bundle>> {
    let mut bundles = Vec::new();
    for packaged in transfer::packaged_mut(manifest) {
        bundles.extend(deliver(repos, packaged).await?);
    }
    Ok(bundles)
}

async fn deliver(repos: &[Repository], packaged: &mut PackagedSpace) -> Result<Option<Bundle>> {
    let Some(kept) = packaged.record.worktree.as_deref() else {
        return Ok(None);
    };
    let repository = packaged.record.repository()?;
    let repo = (repos.iter())
        .find(|repo| &repo.id == repository)
        .context("a workspace belongs to a repository")?;
    let (prerequisite, bundled) = checkpoint_delivery(&repo.path, &kept.checkpoint.commit).await?;
    packaged.prerequisite = prerequisite;
    if !bundled {
        packaged.bundle = None;
        return Ok(None);
    }
    let bundle = Bundle::create(&repo.path, packaged).await?;
    packaged.bundle = Some(std::fs::metadata(bundle.path())?.len());
    Ok(Some(bundle))
}

pub(super) async fn checkpoint_delivery(
    repo: &Path,
    commit: &shoal_refs::CommitId,
) -> Result<(Option<String>, bool)> {
    let shared = shared_commit(repo).await?;
    let bundle = match &shared {
        Some(shared) => {
            !git::is_ancestor(repo, commit.as_str(), shared, git::isolated_command).await?
        }
        None => true,
    };
    Ok(match bundle {
        true => (shared, true),
        false => (Some(commit.to_string()), false),
    })
}

/// In a directory of its own because Git replaces the file.
pub(super) struct Bundle {
    directory: tempfile::TempDir,
}

impl Bundle {
    const NAME: &str = "checkpoint.bundle";

    async fn create(repo: &Path, packaged: &PackagedSpace) -> Result<Self> {
        let bundle = Self {
            directory: tempfile::tempdir()?,
        };
        let checkpoint = &packaged.record.kept_worktree()?.checkpoint;
        let reference = git::checkpoint::reference(&checkpoint.commit);
        let exclude = packaged.prerequisite.as_deref();
        git::bundle::create(repo, &bundle.path(), &reference, exclude).await?;
        Ok(bundle)
    }

    pub(super) fn path(&self) -> PathBuf {
        self.directory.path().join(Self::NAME)
    }
}

async fn shared_commit(repo: &Path) -> Result<Option<String>> {
    let Ok(default) = git::default_branch::locate(repo, DefaultBranchLookup::Cached).await else {
        return Ok(None);
    };
    let Some(remote) = &default.remote else {
        return Ok(None);
    };
    let reference = git::remote_ref(remote, default.name.as_str());
    if !git::ref_exists(repo, &reference).await? {
        return Ok(None);
    }
    let commit = git::revision(repo, &format!("{reference}^{{commit}}"), git::run).await?;
    Ok(Some(commit.trim().to_owned()))
}
