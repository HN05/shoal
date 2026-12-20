//! The replay plays the daemon's Git steps and whatever else moves the
//! default branch: each step takes effect as the spec says, and its report
//! reaches the decisions when the spec delivers it.
use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_refs::CommitId;

use crate::unmerges::decide::{self, Decision, Ending, Event, Next, Took};
use crate::unmerges::record::{UnmergeRecord, UnmergeState};
use crate::unmerges::tests::record;

mod spec;

use spec::Spec;

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 12] {
    [
        ("init", init),
        ("begin", begin),
        ("workerAsks", worker_asks),
        ("replayed", replayed),
        ("moved", moved),
        ("finished", finished),
        ("stepFails", step_fails),
        ("reportArrives", report_arrives),
        ("cancel", cancel),
        ("mainMovesElsewhere", main_moves_elsewhere),
        ("daemonRestarts", daemon_restarts),
        ("workerLost", worker_lost),
    ]
}

/// The commit a replay leaves, which the default branch moves to.
const REPLAYED: &str = "eeee";
/// A commit something other than the unmerge moved the default branch to.
const ELSEWHERE: &str = "ffff";

#[derive(Debug, Clone)]
pub struct Code {
    state: Option<UnmergeState>,
    record: UnmergeRecord,
    ending: Option<Ending>,
    working: bool,
    asked: bool,
    report: Option<(UnmergeState, Took)>,
    main: CommitId,
    moves: i64,
}

impl Default for Code {
    fn default() -> Self {
        let record = record(true);
        Self {
            state: None,
            main: record.planned.tip.clone(),
            record,
            ending: None,
            working: false,
            asked: false,
            report: None,
            moves: 0,
        }
    }
}

impl Code {
    fn state(&self) -> Result<UnmergeState> {
        self.state.context("no unmerge runs")
    }

    fn decide(&mut self, event: &Event<'_>) -> Result<()> {
        let decision = decide::decide(self.state()?, &self.record, event)?;
        self.apply(decision);
        Ok(())
    }

    fn apply(&mut self, decision: Decision) {
        if let Some(record) = decision.record {
            self.record = record;
        }
        match decision.next {
            Next::Stay => {}
            Next::Move(state) => self.state = Some(state),
            Next::End(ending) => {
                self.state = None;
                self.ending = Some(ending);
                self.working = false;
                self.asked = false;
            }
        }
    }

    fn took(&mut self, took: Took) -> Result<()> {
        self.report = Some((self.state()?, took));
        Ok(())
    }

    fn fail(&mut self) -> Result<()> {
        self.took(Took::Failed {
            message: "it broke".to_owned(),
        })
    }

    /// The worker's step and its report are cut off, and the decision
    /// reads where the default branch stands.
    fn recover(&mut self, restarted: bool) -> Result<()> {
        self.report = None;
        self.asked = false;
        self.working = true;
        let main = self.main.clone();
        let default = Some(&main);
        match restarted {
            true => self.decide(&Event::Restarted { default }),
            false => self.decide(&Event::Lost { default }),
        }
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn begin(code: &mut Code, picks: &Picks) -> Result<()> {
    let latest: bool = picks.get("isLatest")?;
    let record = record(!latest);
    *code = Code {
        state: Some(UnmergeState::Starting),
        main: record.planned.tip.clone(),
        record,
        working: true,
        ..Code::default()
    };
    Ok(())
}

fn worker_asks(code: &mut Code, _: &Picks) -> Result<()> {
    code.decide(&Event::Take)?;
    code.asked = code.state.is_some();
    Ok(())
}

fn replayed(code: &mut Code, _: &Picks) -> Result<()> {
    code.took(Took::Replayed {
        target: REPLAYED.into(),
        replayed: 1,
    })
}

fn moved(code: &mut Code, _: &Picks) -> Result<()> {
    let target = (code.record.target.clone()).context("the move has no target")?;
    if code.main == target {
        return code.took(Took::Moved);
    }
    if code.main != code.record.planned.tip {
        return code.fail();
    }
    code.main = target;
    code.moves += 1;
    code.took(Took::Moved)
}

fn finished(code: &mut Code, _: &Picks) -> Result<()> {
    code.took(Took::Finished)
}

fn step_fails(code: &mut Code, _: &Picks) -> Result<()> {
    code.fail()
}

fn report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    let (_, took) = code.report.take().context("no report to deliver")?;
    code.asked = false;
    code.decide(&Event::Took(&took))
}

fn cancel(code: &mut Code, _: &Picks) -> Result<()> {
    code.decide(&Event::Cancel)
}

fn main_moves_elsewhere(code: &mut Code, _: &Picks) -> Result<()> {
    code.main = ELSEWHERE.into();
    Ok(())
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    code.recover(true)
}

fn worker_lost(code: &mut Code, _: &Picks) -> Result<()> {
    code.recover(false)
}

fn observe(code: &Code) -> Spec {
    let (report, reported_at) = match &code.report {
        None => (spec::Report::Nothing, spec::Recorded::NoUnmerge),
        Some((state, Took::Failed { .. })) => (spec::Report::StepFailed, recorded(Some(*state))),
        Some((state, _)) => (spec::Report::Did, recorded(Some(*state))),
    };
    let planned = &code.record.planned;
    let main = match &code.main {
        main if *main == planned.tip => spec::Main::AtTip,
        main if Some(main) == code.record.target.as_ref() => spec::Main::AtTarget,
        _ => spec::Main::Elsewhere,
    };
    Spec {
        recorded: recorded(code.state),
        latest: planned.latest(),
        target_known: code.record.target.is_some(),
        cancelled: code.record.cancelled,
        resumed: code.record.resumed,
        ending: match &code.ending {
            None => spec::Ending::NotEnded,
            Some(Ending::Unmerged) => spec::Ending::Unmerged,
            Some(Ending::Failed { .. }) => spec::Ending::Failed,
            Some(Ending::Cancelled) => spec::Ending::Cancelled,
        },
        working: code.working,
        asked: code.asked,
        report,
        reported_at,
        main,
        moves: code.moves,
    }
}

fn recorded(state: Option<UnmergeState>) -> spec::Recorded {
    match state {
        None => spec::Recorded::NoUnmerge,
        Some(UnmergeState::Starting) => spec::Recorded::Starting,
        Some(UnmergeState::Replaying) => spec::Recorded::Replaying,
        Some(UnmergeState::Moving) => spec::Recorded::Moving,
        Some(UnmergeState::Finishing) => spec::Recorded::Finishing,
    }
}

#[cfg(test)]
mod tests;
