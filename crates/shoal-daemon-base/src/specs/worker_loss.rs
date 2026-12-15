use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{Action, Picks, Replay};

use crate::{
    claims::ClaimId,
    operations::supervision::{
        RecordedStep,
        run::{Phase, Run},
    },
    protocol::operations::{Ended, Failure},
};

mod tests;

#[derive(Serialize, Deserialize, PartialEq)]
struct Spec {
    op: State,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct State {
    attempt: u64,
    running: bool,
    decided: bool,
    finished: bool,
    cancelled: bool,
    advanced: bool,
    losses: u32,
    waiting: bool,
}

fn observe(run: &Run) -> Spec {
    Spec {
        op: State {
            attempt: run.attempt,
            running: run.phase == Phase::Running,
            decided: run.decided.is_some(),
            finished: run.phase == Phase::Finished,
            cancelled: run.cancelled,
            advanced: run.advanced,
            losses: run.losses,
            waiting: run.phase == Phase::Waiting,
        },
    }
}

fn first() -> Run {
    Run::first(ClaimId::new(1))
}

fn replay() -> Replay<Run, Spec> {
    let actions: [(&str, Action<Run>); 12] = [
        ("init", |run, _| {
            *run = first();
            Ok(())
        }),
        ("advance", |run, _| {
            run.record(run.attempt, run.claim, RecordedStep::Advanced)
        }),
        ("decide", |run, _| {
            run.record(run.attempt, run.claim, RecordedStep::Finished(end()))
        }),
        ("stale", stale),
        ("cancelInCommit", |run, _| {
            run.cancel();
            run.assigned();
            Ok(())
        }),
        ("lose", |run, _| {
            run.lost();
            Ok(())
        }),
        ("cancel", |run, _| {
            run.cancel();
            Ok(())
        }),
        ("finishCancel", |run, _| {
            run.finish();
            Ok(())
        }),
        ("recoveredStep", |run, _| {
            run.advance();
            Ok(())
        }),
        ("retry", |run, _| {
            run.retry();
            Ok(())
        }),
        ("replace", |run, _| {
            run.assigned();
            Ok(())
        }),
        ("startFailed", |run, _| {
            run.assigned();
            run.lost();
            Ok(())
        }),
    ];
    Replay::new(first, observe, actions)
}

fn end() -> Ended {
    Ended::Failed(Failure::PushFailed {
        message: "rejected".into(),
    })
}

fn stale(run: &mut Run, _: &Picks) -> Result<()> {
    let report = run.record(run.attempt - 1, run.claim, RecordedStep::Finished(end()));
    ensure!(report.is_err(), "the old worker ended the operation");
    Ok(())
}
