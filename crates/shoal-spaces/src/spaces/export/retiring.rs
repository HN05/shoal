//! Ending a space here that another joined machine took over from the hub's
//! package while this one was offline. See `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;

use super::worktree::checkpointed_work;
use crate::{
    lifecycle::Removal,
    model::{RemovedSpace, Space},
    removal::{InspectionPolicy, NOTHING, UnsavedWork},
    stops::StopRequest,
};
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    /// Keeps a checkpoint of a workspace's files, its agents' sessions and
    /// its branch, and leaves its issues' assignees to the space there.
    /// Returns what opens the work it kept.
    pub async fn retire_space(&self, daemon: &dyn Daemon, space: &Space) -> Result<String> {
        let selector = SpaceSelector::id(&space.id);
        daemon
            .agents()
            .stop_space(&selector, StopRequest::taken_over())
            .await?;
        let unsaved = self.retired_work(daemon, space).await?;
        daemon.assignees().hand_over_assignees(&space.id).await?;
        self.detach_behind(space, &[]).await?;
        let inspection = InspectionPolicy::GitOnly;
        let removed = (self.remove_packaged(daemon, space, &[], unsaved, inspection, None)).await;
        self.attach_behind(space, &[]).await;
        removed?;
        let record = self.removed_space(&SpaceSelector::id(&space.id)).await?;
        Ok(opening(&record))
    }

    /// Remove the record of a pooled start's space, which another machine
    /// claimed or this one gives back: nothing of it stays for `shoal
    /// restore`, since the start goes on from the hub's pool.
    /// Its preparation may not have created a worktree yet, so it goes as
    /// `shoal rm` removes it, which also refuses one whose setup runs.
    pub async fn retire_pooled(&self, daemon: &dyn Daemon, space: &Space) -> Result<()> {
        let removal = Removal::Manual {
            unsaved: &NOTHING,
            inspection: InspectionPolicy::GitOnly,
            release_holds: false,
            taking: None,
            for_repository: false,
            moved: None,
            lives_on: true,
        };
        // The machine that runs the start now owns the assignees this one added.
        daemon.assignees().hand_over_assignees(&space.id).await?;
        self.remove_space(daemon, &space.id, removal).await?;
        let id = space.id.clone();
        (self.store)
            .write(move |db| crate::restore::records::forget(db, &id))
            .await
    }

    /// Runs once a new checkpoint keeps it: a workspace's unsaved files and
    /// detached HEAD, and none of the spaces below it.
    async fn retired_work(&self, daemon: &dyn Daemon, space: &Space) -> Result<UnsavedWork> {
        if space.worktree().is_none() {
            return Ok(UnsavedWork::Confirmed {
                files: false,
                detached_head: None,
                files_restorable: false,
                children: Some(Vec::new()),
            });
        }
        let checkpoint =
            (self.take_checkpoint(daemon, &SpaceSelector::id(&space.id), None)).await?;
        Ok(checkpointed_work(&checkpoint, Some(&[])))
    }
}

/// A workspace's checkpoint as a copy, or a chat's agents' sessions, which
/// their tools continue.
fn opening(record: &RemovedSpace) -> String {
    let id = &record.space_id;
    if let Some(kept) = record.workspace() {
        let number = kept.checkpoint.number;
        return format!("shoal start --copy {id} --checkpoint {number} opens it as a copy");
    }
    let sessions: Vec<String> = (record.agents.iter())
        .filter_map(|agent| {
            let session = agent.record.session.as_ref()?;
            Some(format!("{} session {session}", agent.record.agent))
        })
        .collect();
    match sessions.is_empty() {
        true => "its agent saved no session to continue".into(),
        false => format!("its conversation goes on in {}", sessions.join(", ")),
    }
}
