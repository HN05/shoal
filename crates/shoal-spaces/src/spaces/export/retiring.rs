use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_store::Read;

use super::records::taken;
use super::worktree::checkpointed_work;
use crate::{
    lifecycle::Removal,
    model::{Checkpoint, RemovedSpace, Space},
    removal::{InspectionPolicy, NOTHING, UnsavedWork},
    stops::StopRequest,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::{Retired, Retirement};
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    /// A move under way keeps the copy, whose agents stay stopped. A move that
    /// ends with the copy here restores none of them and tells the hub, which
    /// asks again.
    pub async fn retire_space(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        changed: bool,
    ) -> Result<Retirement> {
        let selector = SpaceSelector::id(&space.id);
        daemon
            .agents()
            .stop_space(&selector, StopRequest::taken_over())
            .await?;
        if taken::moving(&self.store.state(), &space.id) {
            let mut retiring = self.retiring_after_moves.lock().unwrap();
            retiring.insert(space.id.clone());
            return Ok(Retirement::AfterMove);
        }
        let checkpoint = self.retirement_checkpoint(daemon, space).await?;
        let handed_on = match (&checkpoint, changed) {
            (Some(checkpoint), true) => self.hand_on_work(daemon, space, checkpoint).await,
            _ => None,
        };
        let unsaved = retired_work(checkpoint.as_ref());
        daemon.assignees().hand_over_assignees(&space.id).await?;
        self.detach_behind(space, &[]).await?;
        let inspection = InspectionPolicy::GitOnly;
        let removed = (self.remove_packaged(daemon, space, &[], unsaved, inspection, None)).await;
        self.attach_behind(space, &[]).await;
        removed?;
        let record = self.removed_space(&SpaceSelector::id(&space.id)).await?;
        Ok(Retirement::Retired(Retired {
            opens: opening(&record),
            handed_on,
        }))
    }

    /// Nothing of it stays for `shoal restore`. Its preparation may not have
    /// created a worktree yet, so it goes as `shoal rm` removes it, which also
    /// removes the assignees its start added and refuses one whose setup runs.
    pub async fn discard_cut_off_pooled(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        if self.find_space(id).await?.is_some() {
            let removal = Removal::Manual {
                unsaved: &NOTHING,
                inspection: InspectionPolicy::GitOnly,
                release_holds: false,
                taking: Some(&[]),
                for_repository: false,
                moved: None,
                lives_on: true,
            };
            // Reserved, the space takes no new launch: one queued before
            // then, a running agent or a saved one keeps it, and the claim
            // settles it as recorded.
            let (guarded, records) = (id.clone(), self.records.clone());
            let guard = move |db: &Read<'_>| {
                let started = records.queue().queued_agent(db.state(), &guarded).is_some()
                    || !records
                        .executions()
                        .running_agents(db.state(), &guarded)?
                        .is_empty()
                    || !records.saved().of_space(db.state(), &guarded).is_empty();
                anyhow::ensure!(
                    !started,
                    "an agent of space {guarded} was started since its recording was cut off; the space stays"
                );
                Ok(())
            };
            self.remove_space_guarded(daemon, id, removal, guard)
                .await?;
        }
        // A removal cut off after the space went still left this.
        let id = id.clone();
        (self.store)
            .write(move |db| crate::restore::records::forget_moved(db, &id))
            .await
    }

    async fn retirement_checkpoint(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Option<Checkpoint>> {
        if space.worktree().is_none() {
            return Ok(None);
        }
        let selector = SpaceSelector::id(&space.id);
        Ok(Some(self.take_checkpoint(daemon, &selector, None).await?))
    }
}

fn retired_work(checkpoint: Option<&Checkpoint>) -> UnsavedWork {
    match checkpoint {
        Some(checkpoint) => checkpointed_work(checkpoint, Some(&[])),
        None => UnsavedWork::Confirmed {
            files: false,
            detached_head: None,
            files_restorable: false,
            children: Some(Vec::new()),
        },
    }
}

fn opening(record: &RemovedSpace) -> String {
    let id = &record.space_id;
    if let Some(kept) = record.worktree.as_deref() {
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

mod handing_on;
