//! Cancelling a PR's CI at a head the background poll reported conflicting
//! with its base, under `[ci] cancel_on_conflict`: the PR must be rebased
//! before it merges, so nobody uses those runs' results.
use anyhow::{Context, Result};
use shoal_daemon_base::{events, log};
use shoal_forge::{
    ci::{
        run_action::{PlannedCancels, RunActionRequests},
        run_view::{MAX_RUNS, RunViewRequests},
    },
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    ci::{run_action::Run, run_view::RunFilter},
    items::reference::ItemRef,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{events::CiCancelEvent, space_names::SpaceSelector};
use shoal_refs::CommitId;

use crate::{Links, daemon::Daemon, space::LinkSpace};

/// A PR head the background poll newly reported conflicting with its base.
pub struct Conflict {
    pub pr: ItemRef,
    pub head: CommitId,
}

impl Links {
    /// Cancel the waiting and running CI runs at each of `conflicts`, PRs
    /// the workspace `space` owns, where its repository sets
    /// `[ci] cancel_on_conflict`, and record those it cancelled in the
    /// space's log. A failure is logged: the poll reports each conflict
    /// once, and the runs it leaves only cost runner time.
    pub(crate) async fn cancel_conflicting_runs(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        conflicts: Vec<Conflict>,
    ) {
        if conflicts.is_empty() || space.branch().is_none() {
            return;
        }
        match self.cancels_on_conflict(daemon, &space.id).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                log!(
                    "could not tell whether {} cancels CI on conflict: {error:#}",
                    space.id
                );
                return;
            }
        }
        for conflict in conflicts {
            if let Err(error) = self.cancel_at_conflict(&space.id, &conflict).await {
                log!(
                    "could not cancel the CI of {} at {}: {error:#}",
                    conflict.pr,
                    conflict.head.short()
                );
            }
        }
    }

    pub(crate) async fn cancels_on_conflict(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<bool> {
        let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
        let settings = daemon.settings().space_settings(&space).await?;
        Ok(settings.ci.cancel_on_conflict)
    }

    /// Cancel the PR's unfinished runs at the conflicting head, as the
    /// user, and record them in the space `id`'s log.
    async fn cancel_at_conflict(&self, id: &SpaceId, conflict: &Conflict) -> Result<()> {
        let forge = self.forges.item_forge(&conflict.pr).await?;
        if !forge.cancels_listed_runs() {
            log!(
                "skipped cancelling the CI of {}: the forge cannot cancel runs",
                conflict.pr
            );
            return Ok(());
        }
        let account = self.forges.user_account();
        let planned = plan_cancels(&forge, &account, conflict).await?;
        if planned.is_empty() {
            return Ok(());
        }
        let cancel = CiCancelEvent {
            pr: conflict.pr.url().to_owned(),
            commit: conflict.head.clone(),
            runs: forge.cancel_planned(&account, planned).await?,
        };
        let id = id.to_owned();
        self.store
            .write(move |tx| events::record_ci_cancelled(tx, &id, &cancel))
            .await
    }
}

/// The PR's unfinished runs at the conflicting head, among the newest runs
/// `account` lists on `forge`. The listing takes no commit, since Forgejo
/// lists a force-pushed PR's run under an earlier commit than the head it
/// checks.
async fn plan_cancels(
    forge: &ForgeRepo,
    account: &Account,
    conflict: &Conflict,
) -> Result<PlannedCancels> {
    let filter = RunFilter {
        branch: None,
        workflow: None,
        commit: None,
        limit: MAX_RUNS,
    };
    let runs = (forge.list_runs(account, &filter).await)
        .context("could not list the repository's newest runs")?;
    let cancelled = runs
        .into_iter()
        .filter(|run| cancelled_on_conflict(run, conflict));
    Ok(PlannedCancels::new(cancelled.collect()))
}

/// Whether `conflict` cancels `run`: one the forge says ran for the PR on
/// its conflicting head that has not finished. A push or tag run on the
/// same commit names no PR, and its result may still count.
fn cancelled_on_conflict(run: &Run, conflict: &Conflict) -> bool {
    let for_pr = (conflict.pr.pull()).is_ok_and(|number| run.pull == Some(number));
    for_pr && run.commit.as_ref() == Some(&conflict.head) && run.state.unfinished()
}

#[cfg(test)]
mod tests;
