//! Replays the traces of `specs/merges.qnt` against the decisions of a
//! local merge. The replay plays the workers and the repository: a
//! worker's report of a step reaches the decisions when the spec delivers
//! it, and a lost worker's recovery reads what the repository shows.
use anyhow::{Context, Result, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_protocol::protocol::operations::Failure;
use shoal_protocol::protocol::operations::merge::MergeEvent;

use crate::merges::decide::{self, Decision, Ending, Event, Facts, Next};
use crate::merges::record::{MergeRecord, MergeState};
use crate::merges::tests::{landed, origin, planned, record};

mod spec;

use spec::Spec;

/// The replay of the spec's traces.
pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

/// Each of the spec's actions, by name.
pub fn actions() -> [(&'static str, Action<Code>); 12] {
    [
        ("init", init),
        ("begin", begin),
        ("mergePlanned", merge_planned),
        ("mergeLands", merge_lands),
        ("pushPublishes", push_publishes),
        ("stepFails", step_fails),
        ("reportArrives", report_arrives),
        ("staleReportArrives", stale_report_arrives),
        ("cancel", cancel),
        ("daemonRestarts", daemon_restarts),
        ("workerLost", worker_lost),
        ("workerReplaced", worker_replaced),
    ]
}

/// A merge's record, with the workers and the repository the replay plays.
#[derive(Debug, Clone)]
pub struct Code {
    /// Where the merge stands; none once it ended.
    state: Option<MergeState>,
    record: MergeRecord,
    ending: Option<Ending>,
    /// The merge's options ask it to push.
    pushes: bool,
    working: bool,
    /// The workers started for the merge so far.
    workers: u64,
    report: Option<MergeEvent>,
    /// The report a worker that no longer carries the merge out still
    /// holds, with that worker.
    stale: Option<(String, MergeEvent)>,
    landed: bool,
    merges: i64,
    published: bool,
    pushed: i64,
    /// The disruptions the spec may still bring on the merge.
    faults: i64,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            state: None,
            record: record(),
            ending: None,
            pushes: false,
            working: false,
            workers: 0,
            report: None,
            stale: None,
            landed: false,
            merges: 0,
            published: false,
            pushed: 0,
            faults: 0,
        }
    }
}

impl Code {
    fn state(&self) -> Result<MergeState> {
        self.state.context("no merge runs")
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
                self.report = None;
            }
        }
    }

    /// A new worker carries the merge out, as its record names it, and
    /// reports that it began.
    fn start_worker(&mut self) {
        self.workers += 1;
        self.record.worker = Some(format!("merge/{}", self.workers));
        self.working = true;
        self.report = Some(MergeEvent::Begun);
    }

    /// The worker no longer carries the merge out, and keeps the report it
    /// held.
    fn leave_worker(&mut self) {
        let worker = self.record.worker.clone().unwrap_or_default();
        self.stale = self.report.take().map(|event| (worker, event));
        self.working = false;
    }

    /// What the repository shows of the merge, as `merge_facts` reads it.
    fn facts(&self) -> Facts {
        let planned = self.record.planned.as_ref();
        Facts {
            landed: planned.filter(|_| self.landed).map(landed),
            published: self.published,
        }
    }

    /// Decide how the merge goes on after `loss`, and start the worker that
    /// carries it on.
    fn recover(&mut self, loss: &Event<'_>) -> Result<()> {
        self.decide(loss)?;
        if self.state.is_some() {
            self.start_worker();
        }
        Ok(())
    }

    fn spend_fault(&mut self) {
        if self.faults > 0 {
            self.faults -= 1;
        }
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn begin(code: &mut Code, picks: &Picks) -> Result<()> {
    let pushes: bool = picks.get("isPushing")?;
    let mut record = record();
    record.merge.push = Some(pushes);
    *code = Code {
        state: Some(decide::FIRST),
        record,
        pushes,
        faults: 3,
        ..Code::default()
    };
    code.start_worker();
    Ok(())
}

fn merge_planned(code: &mut Code, _: &Picks) -> Result<()> {
    let plan = planned(code.pushes.then(origin));
    code.decide(&Event::Planned(&plan))
}

fn merge_lands(code: &mut Code, _: &Picks) -> Result<()> {
    let planned = code
        .record
        .planned
        .as_ref()
        .context("nothing was planned")?;
    code.report = Some(MergeEvent::Merged {
        merged: Box::new(landed(planned)),
    });
    code.landed = true;
    code.merges += 1;
    Ok(())
}

fn push_publishes(code: &mut Code, _: &Picks) -> Result<()> {
    code.report = Some(MergeEvent::Pushed);
    code.published = true;
    code.pushed += 1;
    Ok(())
}

fn step_fails(code: &mut Code, picks: &Picks) -> Result<()> {
    code.spend_fault();
    let state = code.state()?;
    if picks.get::<bool>("afterEffect")? {
        match state {
            MergeState::Merging => {
                code.landed = true;
                code.merges += 1;
            }
            MergeState::Pushing => {
                code.published = true;
                code.pushed += 1;
            }
        }
    }
    let failure = Failure::Failed {
        message: "it broke".to_owned(),
    };
    let step = decide::step_of(state);
    code.report = Some(MergeEvent::Failed { step, failure });
    Ok(())
}

fn report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    let event = code.report.take().context("no report to deliver")?;
    let worker = code.record.worker.as_deref().unwrap_or_default();
    ensure!(
        decide::carries(&code.record, worker),
        "the merge refuses its worker {worker}"
    );
    let facts = match event {
        MergeEvent::Failed { .. } => code.facts(),
        _ => Facts::default(),
    };
    code.decide(&Event::Worker(&event, &facts))
}

fn stale_report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    let (worker, _) = code.stale.take().context("no stale report to deliver")?;
    // An ended merge keeps no record. The registry revokes a lost worker's
    // token before the record names its replacement, so only the record of
    // a merge with a worker has to refuse the report.
    let refused_before_the_record = code.state.is_none() || !code.working;
    ensure!(
        refused_before_the_record || !decide::carries(&code.record, &worker),
        "the merge takes the report of the worker {worker} it replaced"
    );
    Ok(())
}

fn cancel(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    code.decide(&Event::Cancel)
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    if code.working {
        code.leave_worker();
    }
    let facts = code.facts();
    code.recover(&Event::Restarted(&facts))
}

fn worker_lost(code: &mut Code, _: &Picks) -> Result<()> {
    code.spend_fault();
    code.leave_worker();
    Ok(())
}

fn worker_replaced(code: &mut Code, _: &Picks) -> Result<()> {
    let facts = code.facts();
    code.recover(&Event::Lost(&facts))
}

/// The spec's state that `code` stands for.
fn observe(code: &Code) -> Spec {
    Spec {
        recorded: match code.state {
            None => spec::Recorded::NoMerge,
            Some(MergeState::Merging) => spec::Recorded::Merging,
            Some(MergeState::Pushing) => spec::Recorded::Pushing,
        },
        pushes: code.pushes,
        planned: code.record.planned.is_some(),
        cancelled: code.record.cancelled,
        resumed: code.record.resumed,
        ending: match &code.ending {
            None => spec::Ending::NotEnded,
            Some(Ending::Merged(_)) => spec::Ending::Merged,
            Some(Ending::Failed(_)) => spec::Ending::Failed,
            Some(Ending::Cancelled) => spec::Ending::Cancelled,
        },
        working: code.working,
        report: code
            .report
            .as_ref()
            .map_or(spec::Report::Nothing, spec_report),
        stale: (code.stale.as_ref()).map_or(spec::Report::Nothing, |(_, event)| spec_report(event)),
        landed: code.landed,
        merges: code.merges,
        published: code.published,
        pushed: code.pushed,
        faults: code.faults,
    }
}

fn spec_report(event: &MergeEvent) -> spec::Report {
    match event {
        MergeEvent::Begun => spec::Report::Began,
        MergeEvent::Merged { .. } | MergeEvent::Pushed => spec::Report::Did,
        MergeEvent::Failed { .. } => spec::Report::StepFailed,
    }
}

#[cfg(test)]
mod tests;
