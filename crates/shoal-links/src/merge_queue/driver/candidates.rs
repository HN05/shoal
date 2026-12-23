//! Builds the candidates the decision asks for and reads their statuses.
use anyhow::{Result, bail};
use shoal_forge::ci::checks::CheckRequests;
use shoal_forge_types::{
    ci::{JobState, commit_status::StatusState},
    items::action::MergeMethod,
};
use shoal_git::candidate::{self, Batch, PrOutcome, SquashedPr};

use crate::merge_queue::{
    decide,
    driver::{Round, observe::Observed},
    snapshot::{Candidate, CandidateInputs, Replay},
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
        let mut lasts = Vec::new();
        for (pr, outcome) in inputs.prs.iter().zip(built.prs) {
            match outcome {
                PrOutcome::Replayed { last, .. } => lasts.push(last),
                PrOutcome::Conflicted { .. } => {
                    return Ok(Replay::Conflicts { number: pr.number });
                }
                PrOutcome::Unreplayable { cause, .. } => {
                    let number = pr.number;
                    return Ok(Replay::Unreplayable { number, cause });
                }
            }
        }
        let checks = self.forge.commit_checks(self.account, &built.tip).await?;
        let statuses = (checks.into_iter())
            .map(|check| (check.name, status(check.state)))
            .collect();
        Ok(Replay::Built {
            tip: built.tip,
            lasts,
            statuses,
        })
    }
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

fn status(state: JobState) -> StatusState {
    match state {
        JobState::Waiting | JobState::Running => StatusState::Pending,
        JobState::Failed | JobState::Cancelled => StatusState::Failure,
        JobState::Finished => StatusState::Success,
    }
}

#[cfg(test)]
mod tests;
