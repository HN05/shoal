//! Builds the candidates the decision asks for and reads their statuses.
use std::ops::ControlFlow::{self, Break, Continue};
use std::path::Path;

use anyhow::{Result, bail};
use shoal_forge::ci::checks::CheckRequests;
use shoal_forge_types::{
    ForgeRepo,
    ci::{JobState, checks::CommitCheck},
    items::action::MergeMethod,
};
use shoal_git::{
    candidate::{self, Batch, PrOutcome, SquashedPr},
    conflicts::{changed_between, changed_on_both_sides_unless_merged},
};
use shoal_refs::CommitId;

use crate::merge_queue::{
    committed::sensitive_at,
    decide,
    driver::{Round, observe::Observed, runs::run_of},
    snapshot::{Candidate, CandidateCheck, CandidateInputs, Replay},
    step::Step,
};

/// Halving a batch of `batch_size` until one has not failed, after checking
/// the record, takes far fewer builds.
const MAX_BUILDS: usize = 32;

impl Round<'_> {
    /// Decides the queue's next step, building each candidate the decision
    /// asks for first.
    pub(crate) async fn next_step(&self, observed: &mut Observed) -> Result<Step> {
        for _ in 0..MAX_BUILDS {
            match decide(&observed.snapshot, self.settings) {
                Step::Build(inputs) => {
                    let replay = self.replay(&inputs).await?;
                    (observed.snapshot.candidates).push(Candidate { inputs, replay });
                }
                step => return Ok(step),
            }
        }
        bail!("the merge queue asked for more than {MAX_BUILDS} candidates")
    }

    async fn replay(&self, inputs: &CandidateInputs) -> Result<Replay> {
        let commits = std::iter::once(&inputs.base).chain(inputs.prs.iter().map(|pr| &pr.head));
        for commit in commits {
            if !shoal_git::has_commit(self.checkout, commit.as_str()).await? {
                return Ok(Replay::Unavailable);
            }
        }
        let batch = batch(inputs)?;
        let built = candidate::build(self.checkout, &inputs.base, &batch).await?;
        let replayed = replayed_prs(self.checkout, inputs, built.prs).await?;
        let lasts = match replayed {
            Continue(lasts) => lasts,
            Break(left_out) => return Ok(left_out),
        };
        let checks = self.forge.commit_checks(self.account, &built.tip).await?;
        let checks = (checks.into_iter())
            .map(|check| (check.name.clone(), candidate_check(self.forge, &check)))
            .collect();
        Ok(Replay::Built {
            tip: built.tip,
            lasts,
            checks,
        })
    }
}

/// The replayed last commit of each PR of `inputs`, or the replay that
/// leaves out the first PR the candidate cannot take: one that conflicts, or
/// that changes a sensitive file the candidate before it changed too, as
/// `shoal conflicts` finds them. The base's config lists the sensitive
/// files, so that a record still verifies after its own batch changed the
/// list.
async fn replayed_prs(
    checkout: &Path,
    inputs: &CandidateInputs,
    outcomes: Vec<PrOutcome>,
) -> Result<ControlFlow<Replay, Vec<CommitId>>> {
    let sensitive = sensitive_at(checkout, &inputs.base).await?;
    let mut lasts: Vec<CommitId> = Vec::new();
    for (pr, outcome) in inputs.prs.iter().zip(outcomes) {
        let number = pr.number;
        let last = match outcome {
            PrOutcome::Replayed { last, .. } => last,
            PrOutcome::Conflicted { .. } => return Ok(Break(Replay::Conflicts { number })),
            PrOutcome::Unreplayable { cause, .. } => {
                return Ok(Break(Replay::Unreplayable { number, cause }));
            }
        };
        let before = lasts.last().unwrap_or(&inputs.base);
        let (head, before) = (pr.head.as_str(), before.as_str());
        let files = changed_on_both_sides_unless_merged(checkout, head, before, &sensitive).await?;
        if !files.is_empty() {
            let ahead = changed_ahead(checkout, inputs, &lasts, &files).await?;
            return Ok(Break(Replay::ChangedOnBothSides {
                number,
                files,
                ahead,
            }));
        }
        lasts.push(last);
    }
    Ok(Continue(lasts))
}

/// The PRs ahead in the batch, replayed as `lasts`, whose own commits
/// changed one of `files`.
async fn changed_ahead(
    checkout: &Path,
    inputs: &CandidateInputs,
    lasts: &[CommitId],
    files: &[String],
) -> Result<Vec<u64>> {
    let mut ahead = Vec::new();
    let befores = std::iter::once(&inputs.base).chain(lasts);
    for ((pr, before), last) in inputs.prs.iter().zip(befores).zip(lasts) {
        let changed = changed_between(checkout, before.as_str(), last.as_str()).await?;
        if changed.paths.iter().any(|path| files.contains(path)) {
            ahead.push(pr.number);
        }
    }
    Ok(ahead)
}

fn batch(inputs: &CandidateInputs) -> Result<Batch> {
    let heads = inputs.prs.iter().map(|pr| pr.head.clone());
    Ok(match inputs.method {
        MergeMethod::Rebase => Batch::Rebase(heads.collect()),
        MergeMethod::Squash => Batch::Squash(
            (inputs.prs.iter())
                .map(|pr| SquashedPr {
                    head: pr.head.clone(),
                    message: pr.message.clone(),
                })
                .collect(),
        ),
        MergeMethod::Merge => bail!("the merge queue replays PRs only by rebase or squash"),
    })
}

fn candidate_check(forge: &ForgeRepo, check: &CommitCheck) -> CandidateCheck {
    match check.state {
        JobState::Waiting | JobState::Running => CandidateCheck::Pending,
        JobState::Finished => CandidateCheck::Passed,
        JobState::Failed => CandidateCheck::Failed,
        JobState::Cancelled => CandidateCheck::Cancelled {
            run: run_of(forge, check),
        },
    }
}

#[cfg(test)]
mod tests;
