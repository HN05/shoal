//! Replays the traces of `specs/pull_openings.qnt` against the decisions
//! of a PR opening. The replay plays the worker, the remote and the forge:
//! each step it takes succeeds, and its report reaches the decisions when
//! the spec delivers it.
use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::pull_opening::PullOpeningEvent;
use shoal_protocol::protocol::operations::Failure;

use crate::pull_opening::decide::{self, Decision, Ending, Event, Next};
use crate::pull_opening::record::{PullOpeningRecord, PullOpeningState};
use crate::pull_opening::tests::{opened, opening};

mod spec;

use spec::Spec;

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 11] {
    [
        ("init", init),
        ("begin", begin),
        ("workerBegins", worker_begins),
        ("branchPushed", branch_pushed),
        ("prOpened", pr_opened),
        ("stepFails", step_fails),
        ("reportArrives", report_arrives),
        ("cancel", cancel),
        ("daemonRestarts", daemon_restarts),
        ("workerLost", worker_lost),
        ("answeredWorkerLost", answered_worker_lost),
    ]
}

/// A PR opening's record, with the worker, the remote and the forge the
/// replay plays.
#[derive(Debug, Clone)]
pub struct Code {
    /// Where the opening stands; none once it ended.
    state: Option<PullOpeningState>,
    record: PullOpeningRecord,
    ending: Option<Ending>,
    working: bool,
    begun: bool,
    /// The worker's report of the step of the state it names.
    report: Option<(PullOpeningState, PullOpeningEvent)>,
    push_needs_approval: bool,
    pushed: bool,
    prs: i64,
    push_proposed: bool,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            state: None,
            record: opening(),
            ending: None,
            working: false,
            begun: false,
            report: None,
            push_needs_approval: false,
            pushed: false,
            prs: 0,
            push_proposed: false,
        }
    }
}

impl Code {
    fn state(&self) -> Result<PullOpeningState> {
        self.state.context("no PR opening runs")
    }

    /// Apply what `event` decides, and end the worker with the opening.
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
                self.begun = false;
            }
        }
    }

    /// The worker exits, the daemon having kept `opened` of what it
    /// answered that worker.
    fn lose_worker(&mut self, opened: Option<&OpenOutcome>) -> Result<()> {
        self.report = None;
        self.begun = false;
        self.decide(&Event::Lost { opened })
    }

    /// The worker took the step of the state the opening stands at, which
    /// `event` reports.
    fn took(&mut self, event: PullOpeningEvent) -> Result<()> {
        self.report = Some((self.state()?, event));
        Ok(())
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn begin(code: &mut Code, picks: &Picks) -> Result<()> {
    *code = Code {
        state: Some(decide::FIRST),
        working: true,
        push_needs_approval: picks.get("needsApproval")?,
        ..Code::default()
    };
    Ok(())
}

fn worker_begins(code: &mut Code, _: &Picks) -> Result<()> {
    code.begun = true;
    code.decide(&Event::Worker(&PullOpeningEvent::Begun))
}

fn branch_pushed(code: &mut Code, _: &Picks) -> Result<()> {
    code.pushed |= !code.push_needs_approval;
    code.took(PullOpeningEvent::Pushed {
        held: code.push_needs_approval,
    })
}

fn pr_opened(code: &mut Code, _: &Picks) -> Result<()> {
    match code.record.push_held {
        true => code.push_proposed = true,
        false => code.prs = code.prs.max(1),
    }
    code.took(PullOpeningEvent::Opened { outcome: opened() })
}

fn step_fails(code: &mut Code, _: &Picks) -> Result<()> {
    let step = decide::step_of(code.state()?);
    let failure = Failure::Failed {
        message: "it broke".to_owned(),
    };
    code.took(PullOpeningEvent::Failed { step, failure })
}

fn report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    let (_, event) = code.report.take().context("no report to deliver")?;
    code.decide(&Event::Worker(&event))
}

fn cancel(code: &mut Code, _: &Picks) -> Result<()> {
    code.decide(&Event::Cancel)
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    code.report = None;
    code.working = true;
    code.begun = false;
    code.decide(&Event::Restarted)
}

fn worker_lost(code: &mut Code, _: &Picks) -> Result<()> {
    code.lose_worker(None)
}

fn answered_worker_lost(code: &mut Code, _: &Picks) -> Result<()> {
    code.lose_worker(Some(&opened()))
}

/// The spec's state that `code` stands for.
fn observe(code: &Code) -> Spec {
    let (report, reported_at) = match &code.report {
        None => (spec::Report::Nothing, spec::Recorded::NoOpening),
        Some((state, PullOpeningEvent::Failed { .. })) => {
            (spec::Report::StepFailed, recorded(Some(*state)))
        }
        Some((state, _)) => (spec::Report::Did, recorded(Some(*state))),
    };
    Spec {
        recorded: recorded(code.state),
        push_held: code.record.push_held,
        cancelled: code.record.cancelled,
        resumed: code.record.resumed,
        ending: match &code.ending {
            None => spec::Ending::NotEnded,
            Some(Ending::Opened(_)) => spec::Ending::Opened,
            Some(Ending::Failed(_)) => spec::Ending::Failed,
            Some(Ending::Cancelled) => spec::Ending::Cancelled,
        },
        working: code.working,
        begun: code.begun,
        report,
        reported_at,
        push_needs_approval: code.push_needs_approval,
        pushed: code.pushed,
        prs: code.prs,
        push_proposed: code.push_proposed,
    }
}

fn recorded(state: Option<PullOpeningState>) -> spec::Recorded {
    match state {
        None => spec::Recorded::NoOpening,
        Some(PullOpeningState::Pushing) => spec::Recorded::Pushing,
        Some(PullOpeningState::Opening) => spec::Recorded::Opening,
    }
}

#[cfg(test)]
mod tests;
