//! Cancelling the default branch's CI on commits its tip superseded, under
//! `[ci] cancel_superseded`: only the newest head's result tells whether
//! the default branch is broken.
use std::{collections::HashSet, path::Path};

use anyhow::{Context, Result};
use shoal_daemon_base::log;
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
};
use shoal_git as git;
use shoal_protocol::model::SyncedRepository;
use shoal_refs::{BranchName, CommitId};

use crate::Repositories;

impl Repositories {
    /// Cancel the unfinished runs on the default branch's older commits of
    /// each workflow with a run on its tip, as `synced` left it, where the
    /// repository sets `[ci] cancel_superseded`. A failure is logged, and
    /// the next sync tries again, since a repeated cancel changes nothing.
    pub(crate) async fn cancel_superseded_runs(&self, synced: &SyncedRepository) {
        if let Err(error) = self.cancel_superseded(synced).await {
            log!(
                "could not cancel the superseded CI of repository {}: {error:#}",
                synced.repository_id
            );
        }
    }

    async fn cancel_superseded(&self, synced: &SyncedRepository) -> Result<()> {
        let id = &synced.repository_id;
        if !self.repository_settings(id).await?.ci.cancel_superseded {
            return Ok(());
        }
        let repo = self.repository(id).await?;
        let forge = self.forges.checkout_forge(&repo).await?;
        if !forge.cancels_listed_runs() {
            log!(
                "skipped cancelling the superseded CI of repository {id}: the forge cannot cancel runs"
            );
            return Ok(());
        }
        let tip = &synced.default_branch;
        let account = self.forges.user_account();
        let runs = default_branch_runs(&forge, &account, &tip.branch).await?;
        let planned = superseded(&repo.path, runs, &tip.commit).await?;
        for url in forge.cancel_planned(&account, planned).await? {
            log!("cancelled {url}, which {} superseded", tip.commit.short());
        }
        Ok(())
    }
}

/// The newest runs on `branch`, the default branch, as `account` reads them.
async fn default_branch_runs(
    forge: &ForgeRepo,
    account: &Account,
    branch: &BranchName,
) -> Result<Vec<Run>> {
    let filter = RunFilter {
        branch: Some(branch.to_string()),
        workflow: None,
        commit: None,
        limit: MAX_RUNS,
    };
    (forge.list_runs(account, &filter).await).context("could not list the default branch's runs")
}

/// The unfinished runs among `runs` on commits older than `tip`, which the
/// checkout at `repo` holds in `tip`'s history, of each workflow with a run
/// on `tip`. A run on a commit the checkout lacks may be newer than `tip`,
/// so it stays.
async fn superseded(repo: &Path, runs: Vec<Run>, tip: &CommitId) -> Result<PlannedCancels> {
    let on_tip: HashSet<Option<String>> = (runs.iter())
        .filter(|run| run.commit.as_ref() == Some(tip))
        .map(|run| run.workflow.clone())
        .collect();
    let mut superseded = Vec::new();
    for run in runs {
        let Some(commit) = run.commit.as_ref().filter(|commit| *commit != tip) else {
            continue;
        };
        if run.state.unfinished()
            && on_tip.contains(&run.workflow)
            && git::contains(repo, tip, commit).await?
        {
            superseded.push(run);
        }
    }
    Ok(PlannedCancels::new(superseded))
}

#[cfg(test)]
mod tests;
