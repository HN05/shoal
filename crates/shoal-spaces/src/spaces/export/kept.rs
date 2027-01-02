//! The state a package holds tells whether its space changed since. See
//! `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use std::{collections::HashSet, path::PathBuf, time::UNIX_EPOCH};

use anyhow::Result;
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::Prepared;
use crate::{
    model::{EventCause, KeptPreparation, RemovedSpace, Space},
    transfer::{ExportedSpace, SessionSource, Sessions},
};
use shoal_ids::space_ids::SpaceId;

impl Spaces {
    /// `file` must be new.
    pub async fn write_kept_package(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        file: PathBuf,
    ) -> Result<ExportedSpace> {
        let mut record = match self.kept_preparation(daemon, space).await? {
            Some(preparation) => self.preparing_record(daemon, space, preparation).await?,
            None => self.record_now(daemon, space, None).await?,
        };
        record.progress = crate::progress::carried::blocked_plan(&self.store.state(), &space.id);
        if space.worktree().is_some() {
            record.runs = daemon.queue().kept_runs(&space.id).await?;
        }
        let settings = self.agent_settings_of(daemon, std::iter::once(space)).await;
        let prepared = Prepared::of(daemon, record, Vec::new(), settings).await?;
        self.write_prepared(daemon, prepared, file).await
    }

    pub async fn carried_preparations(
        &self,
        daemon: &dyn Daemon,
        spaces: &[Space],
    ) -> Result<HashSet<SpaceId>> {
        let mut carried = HashSet::new();
        for space in spaces {
            if self.kept_preparation(daemon, space).await?.is_some() {
                carried.insert(space.id.clone());
            }
        }
        Ok(carried)
    }

    async fn preparing_record(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        preparation: KeptPreparation,
    ) -> Result<RemovedSpace> {
        let mut record = (self.removal_record(daemon, &space.id, None, EventCause::Manual)).await?;
        record.agents = self.agents_now(&space.id).await?;
        record.session_files = Vec::new();
        record.worked_in = None;
        record.preparing = Some(Box::new(preparation));
        Ok(record)
    }

    pub async fn package_state(&self, daemon: &dyn Daemon, space: &Space) -> Result<String> {
        let files = match (
            self.kept_preparation(daemon, space).await?,
            space.worktree(),
        ) {
            (Some(preparation), _) => json!(preparation),
            (None, Some(worktree)) => {
                json!(crate::git::checkpoint::files_state(&worktree.path).await?)
            }
            (None, None) => serde_json::Value::Null,
        };
        let state = json!({
            "files": files,
            "sessions": self.session_file_states(daemon, space).await?,
            "records": self.record_state(daemon, space).await?,
        });
        let digest = Sha256::digest(state.to_string());
        Ok(hex::encode(digest))
    }

    async fn session_file_states(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Vec<serde_json::Value>> {
        let sessions = Sessions {
            machine: None,
            agents: self.agents_now(&space.id).await?,
            last_sessions: Vec::new(),
        };
        let repos = match space.repository_id() {
            Some(id) => vec![
                daemon
                    .repositories()
                    .repository(crate::repository::Selector::from(id))
                    .await?,
            ],
            None => Vec::new(),
        };
        let (recorded, _) = self.recorded_environments(daemon, &repos).await;
        let environments = self.space_environments(&space.id, &recorded);
        let settings = daemon.settings().space_settings(space).await?;
        let id = space.id.clone();
        tokio::task::spawn_blocking(move || {
            let (sources, _) =
                crate::transfer::session_sources(&settings, &environments, (&id, &sessions));
            file_states(&sources)
        })
        .await
        .map_err(Into::into)
    }

    pub async fn record_state(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<serde_json::Value> {
        let threads: Vec<_> = (daemon.coordination().open_threads().await?.into_iter())
            .filter(|thread| thread.space_id == space.id)
            .collect();
        // Leave out its place in the queue, which other spaces' work moves.
        let queued: Vec<_> = (daemon
            .coordination()
            .visible_queue(daemon.coordination_daemon())
            .await?
            .into_iter())
        .filter(|entry| entry.space_id.as_ref() == Some(&space.id))
        .map(|entry| json!([entry.id, entry.kind, entry.state, entry.blockers]))
        .collect();
        let runs = match space.worktree() {
            Some(_) => daemon.queue().kept_runs(&space.id).await?,
            None => Vec::new(),
        };
        let state = self.store.state();
        let attached: Vec<_> = (crate::workspace_files::carried::carried(&state, &space.id).iter())
            .map(|file| json!([file.id, file.record.title]))
            .collect();
        Ok(json!({
            "attached_files": attached,
            "completion_notice": self.records.notices().notice_sequence(&state, &space.id).completion,
            "name": space.name,
            "mode": space.mode,
            "narrowing": space.narrowing,
            "links": space.links,
            "review": space.review,
            "progress": space.progress,
            "wake_at": space.wake_at,
            "parent": space.parent,
            "head": space.worktree().map(|worktree| &worktree.head),
            "base": space.worktree().and_then(|worktree| worktree.checkout.base()),
            "base_worktree": space.to_workspace().and_then(|workspace| workspace.base_worktree.clone()),
            "threads": threads,
            "queued": queued,
            "runs": runs,
            "watches": self.records.saved_watches().watch_state(&state, &space.id),
        }))
    }
}

fn file_states(sources: &[SessionSource]) -> Vec<serde_json::Value> {
    (sources.iter())
        .map(|source| {
            let metadata = std::fs::metadata(&source.source).ok();
            let modified = (metadata.as_ref())
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok());
            json!([
                source.source,
                metadata.map(|metadata| metadata.len()),
                modified.map(|modified| modified.as_nanos()),
            ])
        })
        .collect()
}

#[cfg(test)]
mod tests;
