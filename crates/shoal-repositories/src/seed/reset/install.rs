use super::{
    Activity, Daemon, OutputOutcome, Planned, Repositories, Skip, Snapshot, SnapshotFiles, Staging,
    Workspace, WorkspaceState, activity, check_outputs, eligibility,
};
use crate::seed::{
    install::{Dates, Listed, while_updating},
    state::{SeedKey, SeedSlot},
};
use anyhow::{Context as _, Result, ensure};
use shoal_core::fsutil::off_runtime;
use std::collections::HashMap;

impl Repositories {
    pub(super) async fn reset_outputs(
        &self,
        daemon: &dyn Daemon,
        plan: &Planned,
        activity: &Activity,
        snapshots: &HashMap<SeedKey, Option<SnapshotFiles>>,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let ws = plan.workspace.as_ref().context("reset needs a workspace")?;
        let key = plan.seed().context("reset needs a seed")?;
        let seed = snapshots
            .get(&key)
            .and_then(Option::as_ref)
            .context("reset needs a seed snapshot")?;
        let slot = self.seeds.slot(&key);
        let _reset = slot.reset.lock().await;
        let _reading = slot.read_snapshot().await;
        let layout = &seed.layout;
        layout.ensure_owned()?;
        let staging = Staging::of(layout);
        staging
            .purge()
            .await
            .context("could not purge staging before the reset")?;
        ensure!(
            Snapshot::open(layout)?.as_ref() == Some(seed.snapshot.as_ref()),
            "seed changed during cleanup, retry the reset"
        );
        let result = self
            .install_outputs(daemon, (seed, &slot), ws, activity, &staging, bytes)
            .await;
        let purge = slot.purge_after_reset(&staging).await;
        finish_reset(result, purge)
    }

    async fn install_outputs(
        &self,
        daemon: &dyn Daemon,
        (seed, slot): (&SnapshotFiles, &SeedSlot),
        ws: &Workspace,
        activity: &Activity,
        staging: &Staging,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let layout = &seed.layout;
        let destination = staging.prepare(&seed.snapshot.paths)?;
        // A reset keeps the worktree's private directory.
        self.stage_outputs(
            slot,
            layout,
            &seed.snapshot,
            (&destination, None),
            &seed.snapshot.paths,
        )
        .await?;
        let installing = self.install_reserved(seed, ws, activity, staging, bytes);
        let outcome = while_updating(daemon, ws, installing).await?;
        Ok(outcome.unwrap_or(OutputOutcome::Skipped(Skip::NotReady)))
    }

    async fn install_reserved(
        &self,
        seed: &SnapshotFiles,
        ws: &Workspace,
        activity: &Activity,
        staging: &Staging,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        if let Err(reason) = activity.check(&self.store.state(), ws, WorkspaceState::Updating) {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let layout = &seed.layout;
        if let Some(reason) = check_outputs(layout, &ws.path, &seed.snapshot.paths).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let began = staging.now()?;
        let changed = match eligibility::inputs(&ws.path, &seed.snapshot).await? {
            Ok(changed) => changed,
            Err(reason) => return Ok(OutputOutcome::Skipped(reason)),
        };
        let swap = activity::Swap {
            workspace: ws.clone(),
            staging: staging.clone(),
            snapshot: seed.snapshot.clone(),
            bytes,
        };
        let (snapshot, root) = (seed.snapshot.clone(), ws.path.clone());
        let listed = Listed { began, changed };
        let touching = move || Dates::touch_changed(&snapshot, &root, &listed);
        let dates = off_runtime::run(touching).await?;
        let activity = activity.clone();
        let outcome = self.store.write(move |tx| activity.apply(tx, swap)).await?;
        if matches!(outcome, OutputOutcome::Reset { .. }) {
            off_runtime::run(move || dates.restore()).await?;
        }
        Ok(outcome)
    }
}

impl SeedSlot {
    async fn purge_after_reset(&self, staging: &Staging) -> Result<()> {
        #[cfg(feature = "test-support")]
        if self
            .fail_next_reset_purge
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return Err(std::io::Error::from(rustix::io::Errno::NOTEMPTY).into());
        }
        staging.purge().await
    }
}

fn finish_reset(result: Result<OutputOutcome>, purge: Result<()>) -> Result<OutputOutcome> {
    purge.with_context(|| match &result {
        Ok(OutputOutcome::Reset { .. }) => {
            "Shoal reset the outputs but could not delete the old outputs. The log records only an estimate".to_owned()
        }
        Ok(_) => "could not purge staging after skipping the reset".to_owned(),
        Err(reset) => format!("reset failed ({reset:#}) and Shoal could not purge staging"),
    })?;
    result
}
