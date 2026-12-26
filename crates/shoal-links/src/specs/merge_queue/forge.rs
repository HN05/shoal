//! The forge and CI as the spec models them: pushes that fail unless the
//! queue is as the deciding snapshot read it, and users who label, push and
//! move branches.
use anyhow::{Context, Result, bail};
use shoal_core::test_support::replay::Picks;

use super::caller::{self, commit, commit_id};
use super::spec::{self, Branch, Checks, Commit, Label, LabelAt, PrHead, PrState, Queue, Record};
use super::{Code, empty};
use crate::merge_queue::step::{Batch, Step};

const LAST_HEAD: i64 = 1;
const USER_VERSIONS: usize = 3;

fn forged() -> Commit {
    Commit {
        base: -1,
        prs: Vec::new(),
    }
}

fn branch_commit(forge: &spec::Forge) -> Option<&Commit> {
    match &forge.queue.branch {
        Branch::NoBranch => None,
        Branch::At(commit) => Some(commit),
    }
}

fn push(forge: &mut spec::Forge, batch: &Batch, read: &Queue) -> Result<()> {
    if forge.queue == *read {
        let record = caller::record(forge, &batch.record)?;
        forge.queue = Queue {
            branch: Branch::At(commit(&batch.record.tip)?),
            record: Record::Recorded(record),
        };
    }
    Ok(())
}

pub(super) fn apply(forge: &mut spec::Forge, step: &Step, read: &Queue) -> Result<()> {
    match step {
        Step::Wait => {}
        Step::RemoveLabel { number, .. } | Step::Unlabel { number } => {
            forge
                .labels
                .insert(i64::try_from(*number)?, Label::Unlabelled);
        }
        Step::Start(batch) | Step::Replace(batch) => push(forge, batch, read)?,
        Step::Land { base, tip } => {
            let head = forge.history.last().map(commit_id);
            if head.as_ref() == Some(base) && forge.queue.record == read.record {
                forge.history.push(commit(tip)?);
                if let Record::Recorded(record) = &mut forge.queue.record {
                    record.landing = true;
                }
            }
        }
        Step::MarkMerged {
            number,
            commit: merged,
        } => {
            let state = (forge.pr_states)
                .get_mut(&i64::try_from(*number)?)
                .context("no such PR")?;
            if *state == PrState::Open {
                *state = PrState::Merged(commit(merged)?);
            }
        }
        Step::DeleteQueueBranch => {
            if forge.queue == *read {
                forge.queue = empty();
            }
        }
        Step::Build(_) => bail!("a build is no step the forge takes"),
    }
    Ok(())
}

fn pr(picks: &Picks) -> Result<i64> {
    picks.get("pr")
}

pub(super) fn label_added(code: &mut Code, picks: &Picks) -> Result<()> {
    let pr = pr(picks)?;
    let forge = &mut code.forge;
    let head = forge.heads[&pr];
    let at = forge.clock;
    forge
        .labels
        .insert(pr, Label::Labelled(LabelAt { at, head }));
    forge.clock += 1;
    Ok(())
}

pub(super) fn label_removed(code: &mut Code, picks: &Picks) -> Result<()> {
    code.forge.labels.insert(pr(picks)?, Label::Unlabelled);
    Ok(())
}

pub(super) fn pr_pushed(code: &mut Code, picks: &Picks) -> Result<()> {
    let pr = pr(picks)?;
    let head = code.forge.heads.get_mut(&pr).context("no such PR")?;
    if *head >= LAST_HEAD {
        bail!("the PR pushed past its last head");
    }
    *head += 1;
    code.forge.checks.insert(pr, Checks::Pending);
    Ok(())
}

pub(super) fn own_checks_finish(code: &mut Code, picks: &Picks) -> Result<()> {
    let checks = match picks.get::<bool>("passes")? {
        true => Checks::Passed,
        false => Checks::Failed,
    };
    code.forge.checks.insert(pr(picks)?, checks);
    Ok(())
}

pub(super) fn default_moved(code: &mut Code, _: &Picks) -> Result<()> {
    let history = &mut code.forge.history;
    if history.len() > USER_VERSIONS {
        bail!("the user moved the default branch too often");
    }
    let base = i64::try_from(history.len())?;
    history.push(Commit {
        base,
        prs: Vec::new(),
    });
    Ok(())
}

pub(super) fn ci_finishes(code: &mut Code, picks: &Picks) -> Result<()> {
    let tested = branch_commit(&code.forge)
        .context("no queue branch")?
        .clone();
    match picks.get::<bool>("passes")? {
        true => code.forge.passed.insert(tested),
        false => code.forge.failed.insert(tested),
    };
    Ok(())
}

pub(super) fn ci_rerun_passes(code: &mut Code, _: &Picks) -> Result<()> {
    let tested = branch_commit(&code.forge)
        .context("no queue branch")?
        .clone();
    code.forge.failed.remove(&tested);
    code.forge.passed.insert(tested);
    Ok(())
}

pub(super) fn queue_forged(code: &mut Code, _: &Picks) -> Result<()> {
    let forge = &mut code.forge;
    let base = i64::try_from(forge.history.len() - 1)?;
    let claimed = PrHead {
        pr: 1,
        head: forge.heads[&1],
    };
    forge.queue = Queue {
        branch: Branch::At(forged()),
        record: Record::Recorded(spec::RecordOf {
            tip: forged(),
            base,
            prs: vec![claimed],
            landing: false,
        }),
    };
    Ok(())
}

pub(super) fn read_fails(code: &mut Code, picks: &Picks) -> Result<()> {
    code.forge.unread.insert(pr(picks)?);
    Ok(())
}

pub(super) fn read_recovers(code: &mut Code, picks: &Picks) -> Result<()> {
    code.forge.unread.remove(&pr(picks)?);
    Ok(())
}

pub(super) fn queue_branch_moved(code: &mut Code, _: &Picks) -> Result<()> {
    code.forge.queue.branch = Branch::At(forged());
    Ok(())
}
