//! The Git bundles of the workspace checkpoints a package carries, and the
//! commit of the default branch each leaves out for the importer to fetch.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::{
    git::{self, default_branch::DefaultBranchLookup},
    model::Repository,
    transfer::{self, Manifest, PackagedSpace},
};

/// Decide how the checkpoint of each workspace `manifest` packages, of one
/// of `repos`, reaches the importer, recording it there, and bundle those
/// the default branch the importer fetches lacks, in the order
/// [`transfer::export`] writes them.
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

/// Decide how the checkpoint of the workspace `packaged` holds, of one of
/// `repos`, reaches the importer, recording it, and bundle it unless the
/// default branch the importer fetches already has it; a chat has none.
async fn deliver(repos: &[Repository], packaged: &mut PackagedSpace) -> Result<Option<Bundle>> {
    let Some(kept) = packaged.record.workspace() else {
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

/// How the checkpoint `commit` of a workspace of the repository at `repo`
/// reaches the importer: the commit of the default branch a bundle of it
/// leaves out, or the commit itself without a bundle when the default
/// branch the importer fetches already has it.
async fn checkpoint_delivery(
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

/// A Git bundle of a package's checkpoint, in a directory of its own because
/// Git replaces the file.
pub(super) struct Bundle {
    directory: tempfile::TempDir,
}

impl Bundle {
    const NAME: &str = "checkpoint.bundle";

    /// Bundle the checkpoint without the prerequisite the importer fetches.
    async fn create(repo: &Path, packaged: &PackagedSpace) -> Result<Self> {
        let bundle = Self {
            directory: tempfile::tempdir()?,
        };
        let checkpoint = &packaged.record.kept_workspace()?.checkpoint;
        let reference = git::checkpoint::reference(&checkpoint.commit);
        let exclude = packaged.prerequisite.as_deref();
        git::bundle::create(repo, &bundle.path(), &reference, exclude).await?;
        Ok(bundle)
    }

    pub(super) fn path(&self) -> PathBuf {
        self.directory.path().join(Self::NAME)
    }
}

/// The default remote's default branch, which the importing repository can
/// fetch, so the bundle leaves out what it has; `None` without one.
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
