use super::{
    Activity, Daemon, OutputOutcome, Planned, Repositories, Skip, Snapshot, SnapshotFiles, Staging,
    Workspace, WorkspaceState, activity, check_outputs, eligibility,
};
use anyhow::{Context as _, Result, ensure};
use shoal_core::process::DirectoryUsers;
use shoal_ids::repository_ids::RepositoryId;
use std::collections::HashMap;

impl Repositories {
    pub(super) async fn reset_outputs(
        &self,
        daemon: &dyn Daemon,
        plan: &Planned,
        activity: &Activity,
        snapshots: &HashMap<RepositoryId, Option<SnapshotFiles>>,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let ws = plan.workspace.as_ref().context("reset needs a workspace")?;
        let seed = snapshots
            .get(&ws.repository.id)
            .and_then(Option::as_ref)
            .context("reset needs a seed snapshot")?;
        let slot = self.seeds.slot(&ws.repository.id);
        let _reset = slot.reset.lock().await;
        let _reading = slot.snapshot().read().await;
        let layout = &seed.layout;
        layout.ensure_owned()?;
        let staging = Staging::of(layout);
        staging.purge().await?;
        ensure!(
            Snapshot::open(layout)?.as_ref() == Some(seed.snapshot.as_ref()),
            "seed changed during cleanup, retry the reset"
        );
        let result = self
            .install_outputs(daemon, seed, ws, activity, &staging, bytes)
            .await;
        staging.purge().await?;
        result
    }

    async fn install_outputs(
        &self,
        daemon: &dyn Daemon,
        seed: &SnapshotFiles,
        ws: &Workspace,
        activity: &Activity,
        staging: &Staging,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let slot = self.seeds.slot(&ws.repository.id);
        let layout = &seed.layout;
        let destination = staging.prepare(&seed.snapshot.paths)?;
        self.stage_outputs(
            &slot,
            layout,
            &seed.snapshot,
            &destination,
            &seed.snapshot.paths,
        )
        .await?;
        let worktrees = daemon.worktrees();
        let reservation = worktrees
            .reserve_lifecycle(&ws.id, WorkspaceState::Updating)
            .await?;
        let result = if reservation.previous() == WorkspaceState::Ready {
            self.install_reserved(seed, ws, activity, staging, bytes)
                .await
        } else {
            Ok(OutputOutcome::Skipped(Skip::NotReady))
        };
        worktrees
            .release_lifecycle(reservation, ws.error.clone())
            .await?;
        result
    }

    async fn install_reserved(
        &self,
        seed: &SnapshotFiles,
        ws: &Workspace,
        activity: &Activity,
        staging: &Staging,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let wrappers =
            match activity.idle_wrappers(&self.store.state(), ws, WorkspaceState::Updating) {
                Ok(wrappers) => wrappers,
                Err(reason) => return Ok(OutputOutcome::Skipped(reason)),
            };
        let layout = &seed.layout;
        if let Some(reason) = check_outputs(layout, &ws.path, &seed.snapshot.paths).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let changed = match eligibility::inputs(&ws.path, &seed.snapshot).await? {
            Ok(changed) => changed,
            Err(reason) => return Ok(OutputOutcome::Skipped(reason)),
        };
        if let Some(reason) = activity
            .process(&DirectoryUsers::default(), ws, &wrappers)
            .await?
        {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let swap = activity::Swap {
            workspace: ws.clone(),
            staging: staging.clone(),
            snapshot: seed.snapshot.clone(),
            bytes,
        };
        let activity = activity.clone();
        seed.snapshot
            .install_reset(&ws.path, changed, async move || {
                self.store.write(move |tx| activity.apply(tx, swap)).await
            })
            .await
    }
}
