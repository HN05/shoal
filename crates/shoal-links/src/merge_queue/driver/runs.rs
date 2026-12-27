//! The CI runs on the queue branch: which there are, which checks are theirs,
//! and the cancel of those the decision names.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use shoal_daemon_base::log;
use shoal_forge::ci::{
    run_action::{PlannedCancels, RunActionRequests},
    run_view::RunViewRequests,
};
use shoal_forge_types::{
    ForgeRepo,
    ci::{checks::CommitCheck, run_action::Run},
    numbers::RunNumber,
};
use shoal_refs::{CommitId, merge_queue_branch};

use crate::merge_queue::{driver::Round, snapshot::QueueRun};

/// The newest runs on the queue branch by number, as the forge served them.
#[derive(Default)]
pub(crate) struct QueueRuns(BTreeMap<RunNumber, Run>);

impl QueueRuns {
    fn new(forge: &ForgeRepo, runs: Vec<Run>) -> Result<Self> {
        let numbered = |run: Run| Ok((forge.run(&run.url)?.0, run));
        Ok(Self(runs.into_iter().map(numbered).collect::<Result<_>>()?))
    }

    pub(crate) fn newest(&self) -> Option<RunNumber> {
        self.0.keys().next_back().copied()
    }

    /// `checks` without those of the queue branch's runs. A PR that sits on
    /// the default branch's head can be its own candidate, whose checks are
    /// not the PR's own.
    pub(crate) fn without_queue_checks(
        &self,
        forge: &ForgeRepo,
        checks: Vec<CommitCheck>,
    ) -> Vec<CommitCheck> {
        let of_queue =
            |check: &CommitCheck| run_of(forge, check).is_some_and(|run| self.0.contains_key(&run));
        (checks.into_iter())
            .filter(|check| !of_queue(check))
            .collect()
    }
}

/// The CI run `check` links, unless it links something else.
pub(crate) fn run_of(forge: &ForgeRepo, check: &CommitCheck) -> Option<RunNumber> {
    forge.run(&check.target).ok().map(|(number, _)| number)
}

impl Round<'_> {
    /// None on a forge that cannot list or cancel runs. Elsewhere a failed
    /// read ends the round, since a decision without the runs would hold
    /// earlier cancellations against a PR.
    pub(crate) async fn queue_runs(&self) -> Result<QueueRuns> {
        if !self.forge.cancels_listed_runs() {
            return Ok(QueueRuns::default());
        }
        let branch = merge_queue_branch(self.default_branch);
        let runs = (self.forge.newest_runs(self.account, branch.as_str()))
            .await
            .with_context(|| format!("list the CI runs on {branch}"))?;
        QueueRuns::new(self.forge, runs)
    }

    pub(crate) async fn unfinished_runs(
        &self,
        runs: &QueueRuns,
        default_head: &CommitId,
    ) -> Result<Vec<QueueRun>> {
        let mut unfinished = Vec::new();
        for (&number, run) in &runs.0 {
            let Some(commit) = run.commit.clone().filter(|_| run.state.unfinished()) else {
                continue;
            };
            let landed = shoal_git::contains(self.checkout, default_head, &commit).await?;
            unfinished.push(QueueRun {
                number,
                commit,
                landed,
            });
        }
        Ok(unfinished)
    }

    /// Cancels each run on its own, so that one the forge refuses holds up
    /// none of the others. The next round reads which are left.
    pub(crate) async fn cancel_runs(&self, numbers: &[RunNumber], runs: &QueueRuns) {
        for run in numbers.iter().filter_map(|number| runs.0.get(number)) {
            let planned = PlannedCancels::new(vec![run.clone()]);
            match self.forge.cancel_planned(self.account, planned).await {
                Ok(_) => log!("merge queue: cancelled {} of a replaced batch", run.url),
                Err(error) => log!("merge queue: {error:#}"),
            }
        }
    }
}

#[cfg(test)]
mod tests;
