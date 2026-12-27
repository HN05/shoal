//! Carries out the decision's step on the forge. Each push expects every ref
//! it changes as the snapshot read it, so a step decided on an older snapshot
//! changes nothing, and the next round reads the forge again.
use std::time::Duration;

use anyhow::{Context, Result};
use shoal_daemon_base::log;
use shoal_forge::{
    branches::BranchRequests,
    ci::checks::CheckRequests,
    items::{action::ActionRequests, merging::MergeRequests},
};
use shoal_forge_types::{
    capability::Capability,
    ci::{JobState, checks::CommitCheck, job_failure::JobFailure},
    items::{
        action::{Action, Edit},
        item::Current,
        link::ItemKind,
        merging::MarkRefused,
    },
    numbers::PullNumber,
};
use shoal_git::leased_push::{self, RefUpdate, UpdateOutcome};
use shoal_refs::{CommitId, merge_queue_branch};

use crate::merge_queue::{
    comments::{FailedCheck, Queue, removal_comment},
    driver::{Round, observe::Observed},
    record::{StoredRecord, record_ref},
    snapshot::TipRecord,
    step::{Batch, Removal, Step},
};

/// How long the queue waits for a failed candidate's log before it takes
/// the PR out without the log's failing step and tests.
const LOG_READ: Duration = Duration::from_secs(20);

/// What the forge did with a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Taken {
    /// The step is done, or a ref moved since the snapshot and the next
    /// round decides anew.
    Done,
    /// The forge refuses the step until someone changes something, such as
    /// a setting: why, and what to change.
    Refused(String),
}

impl Round<'_> {
    pub(crate) async fn take(&self, step: &Step, observed: &Observed) -> Result<Taken> {
        let done = |taken: Result<()>| taken.map(|()| Taken::Done);
        match step {
            Step::Build(_) | Step::Wait => Ok(Taken::Done),
            Step::RemoveLabel { number, reason } => done(self.remove_label(*number, reason).await),
            Step::Unlabel { number } => done(self.unlabel(*number).await),
            Step::Start(batch) | Step::Replace(batch) => self.push_batch(batch, observed).await,
            Step::Land { base, tip } => self.land(base, tip, observed).await,
            Step::MarkMerged { number, commit } => {
                self.mark_merged(*number, commit, observed).await
            }
            Step::DeleteQueueBranch => self.delete_queue_branch(observed).await,
            Step::CancelRuns(runs) => {
                self.cancel_runs(runs, &observed.runs).await;
                Ok(Taken::Done)
            }
        }
    }

    /// The comment goes first: a crash between the two then repeats the
    /// comment rather than leave the PR without one.
    async fn remove_label(&self, number: u64, reason: &Removal) -> Result<()> {
        let failed = match reason {
            Removal::CandidateFailed { candidate } => self.failed_check(candidate).await,
            _ => None,
        };
        let queue = Queue {
            label: self.label,
            default_branch: self.default_branch,
        };
        let body = removal_comment(&queue, reason, failed.as_ref());
        let comment = Action::Comment {
            body,
            attachments: Vec::new(),
        };
        self.forge
            .apply(self.account, ItemKind::Pr, number, &comment)
            .await?;
        self.unlabel(number).await
    }

    async fn unlabel(&self, number: u64) -> Result<()> {
        let edit = Action::edit(Edit {
            remove_labels: vec![self.label.to_owned()],
            ..Edit::default()
        });
        self.forge
            .apply(self.account, ItemKind::Pr, number, &edit)
            .await?;
        Ok(())
    }

    /// The gating check that failed or was cancelled on `candidate`, for the
    /// comment; none when the forge no longer reports it.
    async fn failed_check(&self, candidate: &CommitId) -> Option<FailedCheck> {
        let checks = self
            .forge
            .commit_checks(self.account, candidate)
            .await
            .ok()?;
        let failed = check_at_fault(checks, &self.settings.checks)?;
        let failure = self.job_failure(candidate, &failed.name).await;
        Some(FailedCheck {
            name: failed.name,
            target: failed.target,
            cancelled: failed.state == JobState::Cancelled,
            failure,
        })
    }

    /// How the check `name` failed on `candidate`, as its job's log says.
    /// A log that cannot be read within [`LOG_READ`] names nothing, so that
    /// the label comes off without it.
    async fn job_failure(&self, candidate: &CommitId, name: &str) -> Option<JobFailure> {
        if !self.forge.supports(Capability::ReadJobLogs) {
            return None;
        }
        let read = self
            .forge
            .failed_commit_check_log(self.account, candidate, name);
        match tokio::time::timeout(LOG_READ, read).await {
            Ok(Ok(log)) => Some(log.failure),
            Ok(Err(error)) => {
                log!("merge queue: the log of {name} on {candidate}: {error:#}");
                None
            }
            Err(_) => {
                log!("merge queue: the log of {name} on {candidate} took too long");
                None
            }
        }
    }

    async fn push_batch(&self, batch: &Batch, observed: &Observed) -> Result<Taken> {
        let record = self.write_record(&batch.record, false).await?;
        let queue = RefUpdate {
            reference: shoal_git::local_ref(&merge_queue_branch(self.default_branch)),
            expected: observed.refs.queue_branch.clone(),
            new: Some(batch.record.tip.clone()),
        };
        self.push(&[queue, self.record_update(observed, Some(record))])
            .await
    }

    /// Moves the default branch and marks the record as landing in one
    /// atomic push, so a replacement decided before the land fails.
    async fn land(&self, base: &CommitId, tip: &CommitId, observed: &Observed) -> Result<Taken> {
        let record =
            (observed.snapshot.record.as_ref()).context("the queue lands only a recorded batch")?;
        let landing = self.write_record(record, true).await?;
        let default = RefUpdate {
            reference: shoal_git::local_ref(self.default_branch),
            expected: Some(base.clone()),
            new: Some(tip.clone()),
        };
        self.push(&[default, self.record_update(observed, Some(landing))])
            .await
    }

    /// A refusal leaves the landing record in place, so the PR stays landed
    /// and a later round marks it once the forge lets it.
    async fn mark_merged(
        &self,
        number: u64,
        commit: &CommitId,
        observed: &Observed,
    ) -> Result<Taken> {
        let Some(pull) = observed.pulls.get(&number) else {
            return Ok(Taken::Done);
        };
        let marked = (self.forge).mark_merged(self.account, PullNumber::new(number), commit);
        if let Err(error) = marked.await {
            let Some(refused) = error.downcast_ref::<MarkRefused>() else {
                return Err(error);
            };
            return Ok(Taken::Refused(format!(
                "the queue landed #{number}, and the forge refuses to mark it merged: \
                 {refused}; the queue lands nothing more until it can, or until #{number} \
                 is closed"
            )));
        }
        self.delete_landed_branch(pull).await?;
        Ok(Taken::Done)
    }

    /// Deletes a landed PR's branch as the repository's own merges would,
    /// unless an open PR builds on it: deleting a PR's base closes the PR.
    async fn delete_landed_branch(&self, pull: &Current) -> Result<()> {
        let (Some(head), Some(branch)) = (&pull.head_sha, pull.local_head_branch(self.forge))
        else {
            return Ok(());
        };
        if !self.forge.merge_rules(self.account).await?.deletes_branch {
            return Ok(());
        }
        let open = self.forge.open_pulls(self.account).await?;
        if open.iter().any(|open| open.base.as_ref() == Some(&branch)) {
            return Ok(());
        }
        let login = self.account.git_login(self.forge).await?;
        let url = self.forge.git_url();
        leased_push::delete_at(&url, &branch, (head, &login), self.inherited).await
    }

    async fn delete_queue_branch(&self, observed: &Observed) -> Result<Taken> {
        let mut updates = vec![self.record_update(observed, None)];
        if let Some(tip) = &observed.refs.queue_branch {
            updates.push(RefUpdate {
                reference: shoal_git::local_ref(&merge_queue_branch(self.default_branch)),
                expected: Some(tip.clone()),
                new: None,
            });
        }
        updates.retain(|update| update.expected.is_some());
        if updates.is_empty() {
            return Ok(Taken::Done);
        }
        self.push(&updates).await
    }

    async fn write_record(&self, record: &TipRecord, landing: bool) -> Result<CommitId> {
        let stored = StoredRecord {
            record: record.clone(),
            landing,
        };
        shoal_git::batch_record::write(self.checkout, &record.tip, &stored.message()).await
    }

    fn record_update(&self, observed: &Observed, new: Option<CommitId>) -> RefUpdate {
        RefUpdate {
            reference: record_ref(self.default_branch),
            expected: observed.refs.record.clone(),
            new,
        }
    }

    /// A ref that moved since the snapshot changes nothing: the next round
    /// reads it again and decides anew.
    async fn push(&self, updates: &[RefUpdate]) -> Result<Taken> {
        let login = self.account.git_login(self.forge).await?;
        let url = self.forge.git_url();
        let pushed = leased_push::update_at(&url, self.checkout, updates, &login, self.inherited);
        Ok(match pushed.await? {
            UpdateOutcome::Updated => Taken::Done,
            UpdateOutcome::Moved(moved) => {
                log!(
                    "merge queue of {}: {} moved since the queue read them",
                    self.forge.path,
                    moved.join(", ")
                );
                Taken::Done
            }
            UpdateOutcome::Refused(refused) => Taken::Refused(format!(
                "the forge refuses the queue's push with the user's login: {}",
                refused.join("; ")
            )),
        })
    }
}

/// The check among the `gating` ones that a candidate did not pass: one that
/// failed before one that was cancelled.
fn check_at_fault(checks: Vec<CommitCheck>, gating: &[String]) -> Option<CommitCheck> {
    let (failed, others): (Vec<_>, Vec<_>) = (checks.into_iter())
        .filter(|check| gating.contains(&check.name))
        .partition(|check| check.state == JobState::Failed);
    (failed.into_iter())
        .chain(others)
        .find(|check| check.state.rerunnable())
}

#[cfg(test)]
mod tests;
