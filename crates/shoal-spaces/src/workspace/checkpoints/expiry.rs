use super::{numbers, retention, rows};
use crate::{
    Spaces, daemon::Daemon, git, model::Repository, time::UnixTime, workspace_files::HomeKey,
};
use anyhow::{Result, ensure};
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{State, Write};
use std::collections::HashSet;

impl Spaces {
    /// Deletes expired checkpoints and removal records, the checkpoints and
    /// imported session files no workspace or removal record owns, and refs
    /// without a checkpoint. Keeps only the file versions code references
    /// still point at, then prunes unreachable loose objects as `git gc`
    /// would. A failure keeps what it concerns for the next pass and does
    /// not skip the rest.
    pub async fn expire_checkpoints(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut failed = Vec::new();
        if let Err(error) = self.store.write(delete_expired_removals).await {
            failed.push(format!("{error:#}"));
        }
        for repo in daemon.repositories().all().await? {
            if let Err(error) = self.expire_repository_checkpoints(daemon, &repo).await {
                failed.push(format!("{}: {error:#}", repo.path.display()));
            }
        }
        if let Err(error) = self.expire_outside_sessions().await {
            failed.push(format!("root_dir: {error:#}"));
        }
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }

    /// Deletes those of chats that neither exist nor have a removal record.
    async fn expire_outside_sessions(&self) -> Result<()> {
        let home = HomeKey::Root(self.config.current().root_dir(&self.paths)?);
        let _refs = self.gates.lock_checkpoints().await;
        self.expire_imported_sessions(&home).await
    }

    /// A busy repository, or one being moved or removed, keeps its refs
    /// until a later pass rather than holding up the others.
    async fn expire_repository_checkpoints(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
    ) -> Result<()> {
        let Some(path) = self.gates.try_lock_repository_path(&repo.id) else {
            return Ok(());
        };
        let Some(git) = self.gates.try_lock_git(&repo.id) else {
            return Ok(());
        };
        if daemon
            .repositories()
            .ensure_available(&repo.id)
            .await
            .is_err()
        {
            return Ok(());
        }
        let repo = &daemon
            .repositories()
            .repository(crate::repository::Selector::from(&repo.id))
            .await?;
        let (changed, sessions) = self.expire_refs(daemon, repo).await?;
        drop(git);
        self.prune(repo, changed, path).await?;
        sessions
    }

    async fn expire_refs(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
    ) -> Result<(bool, Result<()>)> {
        let retention = daemon
            .settings()
            .repository_settings(&repo.id)
            .await?
            .cleanup
            .restore
            .retention();
        let _refs = self.gates.lock_checkpoints().await;
        let kept = self
            .expire_records(&repo.id, UnixTime::now() - retention)
            .await?;
        // An unreadable session file keeps no ref.
        let sessions = (self.expire_imported_sessions(&HomeKey::Repository(repo.clone()))).await;
        let deleted = self.delete_unowned_refs(repo, &kept).await?;
        let changed = daemon.coordination().expire_code_versions(repo).await?;
        Ok((deleted || changed, sessions))
    }

    async fn expire_records(&self, id: &RepositoryId, before: UnixTime) -> Result<HashSet<String>> {
        loop {
            let repository_id = id.clone();
            let expired = (self.store)
                .write(move |db| crate::edits::records::expire(db, &repository_id, before));
            if !expired.await? {
                break;
            }
        }
        let repository_id = id.clone();
        self.store
            .write(move |db| {
                retention::delete_expired(db, &repository_id)?;
                Ok(kept_commits(&db.state(), &repository_id))
            })
            .await
    }

    /// Deleted checkpoints leave such refs, and so does a write that failed
    /// between the record and the ref. True when one was deleted.
    async fn delete_unowned_refs(&self, repo: &Repository, kept: &HashSet<String>) -> Result<bool> {
        let mut deleted = false;
        for (reference, commit) in git::checkpoint::saved_refs(&repo.path).await? {
            if !kept.contains(commit.as_str()) {
                deleted |= git::checkpoint::delete_at(&repo.path, &reference, &commit).await?;
            }
        }
        Ok(deleted)
    }
}

/// Also deletes the numbering of worktrees that neither exist nor have a
/// removal record or checkpoint left.
fn delete_expired_removals(db: &Write<'_>) -> Result<()> {
    crate::restore::records::forget_expired(db)?;
    crate::worktree_removals::records::forget_expired(db, crate::time::UnixTime::now());
    delete_unowned_numbering(db)
}

/// Deletes the checkpoint numbering of worktrees that neither exist nor
/// have a removal record or checkpoint left.
fn delete_unowned_numbering(tx: &Write<'_>) -> Result<()> {
    let state = tx.state();
    numbers::forget_unless(tx, |id| {
        Ok(retention::owned(&state, id) || rows::any_of_worktree(&state, id))
    })
}

/// Read at once, so a pass over thousands of refs does not look up each.
fn kept_commits(state: &State, repository_id: &RepositoryId) -> HashSet<String> {
    (rows::of_repository(state, repository_id).into_iter())
        .map(|checkpoint| checkpoint.commit.to_string())
        .collect()
}
