use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SentCheckpoint;
use shoal_protocol::protocol::{self, Body, Response};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;
use std::path::Path;
use std::time::Duration;
use tokio::net::UnixStream;

use crate::{
    alerts::AlertKind,
    frames::OperationGuard,
    git, log,
    model::{Checkpoint, CheckpointCause, Workspace},
    time::UnixTime,
};

impl Spaces {
    /// Answers `request_id` first, then again with the checkpoint of
    /// `workspace` it kept of the work its copy on the machine named `from`
    /// held, which `sent` describes and whose bundle follows on `stream`,
    /// holding `guard` until then. Tells the workspace's agent of it.
    pub async fn receive_checkpoint(
        &self,
        daemon: &dyn Daemon,
        mut stream: UnixStream,
        request_id: u64,
        (workspace, from, sent): (SpaceSelector, String, SentCheckpoint),
        guard: OperationGuard,
    ) -> Result<()> {
        protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
        let kept = (self.keep_sent(daemon, &mut stream, &workspace, (&from, &sent))).await;
        let body = match kept {
            Ok((workspace, Kept::New(checkpoint))) => {
                self.tell_returned(daemon, &workspace, &checkpoint, &from)
                    .await;
                Body::Checkpoint(checkpoint)
            }
            Ok((_, Kept::Earlier(checkpoint))) => Body::Checkpoint(checkpoint),
            Err(error) => daemon.operations().failure(&error),
        };
        protocol::write(&mut stream, &Response::new(request_id, body)).await?;
        drop(guard);
        Ok(())
    }

    /// Reads the bundle until the caller ends its side, fetches its commits
    /// and keeps them as a checkpoint of the workspace `selector` names,
    /// or finds the one an earlier try of the same work kept.
    async fn keep_sent(
        &self,
        daemon: &dyn Daemon,
        stream: &mut UnixStream,
        selector: &SpaceSelector,
        (from, sent): (&str, &SentCheckpoint),
    ) -> Result<(Workspace, Kept)> {
        let workspace = self.workspace(selector).await?;
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("checkpoint.bundle");
        crate::carried_commits::receive_file(stream, &file).await?;
        let selector = crate::repository::Selector::from(workspace.repository_id());
        // The default branch's fetch takes the repository's Git gate itself.
        if let Some(prerequisite) = &sent.prerequisite {
            let repo = daemon.repositories().repository(selector.clone()).await?;
            (self.fetch_missing(daemon, &repo, &prerequisite.as_str().into())).await?;
        }
        let (repo, _git) = daemon.repositories().lock_repository(selector).await?;
        let _refs = self.gates.lock_checkpoints().await;
        let reference = git::checkpoint::reference(&sent.commit);
        match sent.bundled {
            true => git::bundle::fetch(&repo.path, &file, &reference).await?,
            false => git::checkpoint::save(&repo.path, &reference, &sent.commit).await?,
        }
        let settings = daemon.settings().workspace_settings(&workspace).await?;
        let retention = settings.cleanup.restore.retention();
        let returned = returned(&workspace, (from, sent), UnixTime::now(), retention);
        if let Some(earlier) = self.earlier_return(&repo.path, &returned).await? {
            return Ok((workspace, Kept::Earlier(earlier)));
        }
        let space = workspace.id.clone();
        let checkpoint = self
            .store
            .write(move |tx| keep_returned(tx, &space, returned))
            .await?;
        Ok((workspace, Kept::New(checkpoint)))
    }

    /// The checkpoint an earlier try kept of the work `returned` keeps: from
    /// the same machine, at the same HEAD, with the same files. A retried
    /// retirement takes a new snapshot of the same files, under another
    /// commit. The caller holds the checkpoint gate.
    async fn earlier_return(
        &self,
        repo: &Path,
        returned: &Checkpoint,
    ) -> Result<Option<Checkpoint>> {
        let id = returned.worktree_id.clone();
        let kept = (self.store)
            .read(move |db| super::worktree_checkpoints(db, &id))
            .await?;
        let candidates = (kept.into_iter())
            .filter(|kept| kept.name == returned.name && kept.head == returned.head);
        for candidate in candidates {
            if git::checkpoint::same_files(
                repo,
                candidate.commit.as_str(),
                returned.commit.as_str(),
            )
            .await?
            {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }

    /// Tell the agent of `workspace` that `checkpoint` keeps the work the
    /// copy on the machine named `from` held. A failure is only logged.
    async fn tell_returned(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        checkpoint: &Checkpoint,
        from: &str,
    ) {
        let text = returned_message(checkpoint, from);
        let told = (daemon.messages())
            .queue_agent_message(&workspace.id, AlertKind::SpaceDiverged, text)
            .await;
        if let Err(error) = told {
            log!(
                "the agent of {} was not told of checkpoint {}: {error:#}",
                workspace.name,
                checkpoint.number
            );
        }
    }
}

/// A checkpoint a machine's retired copy sent: a new one, or the one an
/// earlier try of the same work kept.
enum Kept {
    New(Checkpoint),
    Earlier(Checkpoint),
}

/// A checkpoint of `workspace`, created `now` and kept for `retention`,
/// named for the machine `from` whose copy held the work `sent` keeps.
fn returned(
    workspace: &Workspace,
    (from, sent): (&str, &SentCheckpoint),
    now: UnixTime,
    retention: Duration,
) -> Checkpoint {
    Checkpoint {
        worktree_id: workspace.repository.worktree.id.clone(),
        repository_id: workspace.repository_id().clone(),
        number: Default::default(),
        name: Some(format!("From machine {from}")),
        cause: CheckpointCause::Manual,
        branch: sent.branch.clone(),
        head: sent.head.clone(),
        commit: sent.commit.clone(),
        files_omitted: sent.files_omitted,
        created_at: now,
        expires_at: now + retention,
    }
}

/// `checkpoint` of the workspace `space` under the worktree's next number.
/// Refused once the space is no longer here, as after it moved to another
/// machine while the bundle arrived.
fn keep_returned(tx: &Write<'_>, space: &SpaceId, checkpoint: Checkpoint) -> Result<Checkpoint> {
    ensure!(
        shoal_store::spaces::exists(&tx.state(), space),
        "space {space} is no longer on this machine"
    );
    let number = super::insert_numbered(tx, &checkpoint);
    Ok(Checkpoint {
        number,
        ..checkpoint
    })
}

/// What the agent reads of `checkpoint`, which keeps the work the copy of
/// its space on the machine named `from` held beyond the package it was
/// taken over from.
fn returned_message(checkpoint: &Checkpoint, from: &str) -> String {
    let (number, short) = (checkpoint.number, checkpoint.commit.abbreviated(7));
    format!(
        "Machine {from} is back and retired its copy of this space, which held work the package this space continued from lacks. Checkpoint {number} keeps that work, its commits and changed files, at commit {short}. Nothing merged on its own: compare it with your work, as git diff HEAD {short} does, and take what you need."
    )
}

#[cfg(test)]
mod tests;
