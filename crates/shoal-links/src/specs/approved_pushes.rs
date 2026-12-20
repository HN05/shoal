//! The replay plays the worker, the remote and the forge, and delivers each
//! report the spec delivers to the decisions. The registry's binding, which
//! refuses a replaced attempt's report, keeps such a report from them.
use anyhow::{Context, Result, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus, Specification, Target};
use shoal_protocol::links::approved_push::{ApprovedPushAction, ApprovedPushEvent};
use shoal_protocol::protocol::operations::Failure;

use crate::approved_push::decide::{self, Decided, Decision, Ending, Event, Next, Step};
use crate::approved_push::record::{ApprovedPushRecord, ApprovedPushState};
use crate::approved_push::tests::approved;
use crate::proposals::proposal;

mod spec;

use spec::{Remote, Spec};

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 14] {
    [
        ("init", init),
        ("begin", begin),
        ("workerBegins", worker_begins),
        ("workerPushes", worker_pushes),
        ("workerChecks", worker_checks),
        ("stepFails", step_fails),
        ("reportArrives", report_arrives),
        ("staleReportArrives", stale_report_arrives),
        ("daemonDecides", daemon_decides),
        ("decisionFails", decision_fails),
        ("cancel", cancel),
        ("workerLost", worker_lost),
        ("daemonRestarts", daemon_restarts),
        ("remoteMoves", remote_moves),
    ]
}

#[derive(Debug, Clone)]
pub struct Code {
    state: Option<ApprovedPushState>,
    record: ApprovedPushRecord,
    ending: Option<Ending>,
    request_pushing: bool,
    request_approved: bool,
    attempt: i64,
    working: bool,
    begun: bool,
    action: Option<ApprovedPushAction>,
    report: Option<(i64, ApprovedPushEvent)>,
    remote: Remote,
    approved_landed: bool,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            state: None,
            record: approved(),
            ending: None,
            request_pushing: false,
            request_approved: false,
            attempt: 0,
            working: false,
            begun: false,
            action: None,
            report: None,
            remote: Remote::Seen,
            approved_landed: false,
        }
    }
}

impl Code {
    fn state(&self) -> Result<ApprovedPushState> {
        self.state.context("no approved push is recorded")
    }

    fn decide(&mut self, event: &Event<'_>) -> Result<()> {
        let decision = decide::decide(self.state()?, &self.record, event)?;
        self.apply(decision);
        Ok(())
    }

    /// As `operation::apply` and `operation::settle_request` record it.
    fn apply(&mut self, decision: Decision) {
        if let Some(record) = decision.record {
            self.record = record;
        }
        match decision.next {
            Next::Stay => {}
            Next::Move(state) => self.state = Some(state),
            Next::End(ending) => {
                self.request_approved = matches!(ending, Ending::Decided(_));
                self.request_pushing = false;
                self.state = None;
                self.ending = Some(ending);
                self.working = false;
                self.begun = false;
            }
        }
    }

    fn next_attempt(&mut self) {
        self.attempt += 1;
        self.working = true;
        self.begun = false;
        self.action = None;
    }

    fn reports(&mut self, event: ApprovedPushEvent) {
        self.report = Some((self.attempt, event));
    }

    fn decided(&self) -> Decided {
        let push = Specification::Push(self.record.push.clone());
        let destination = &self.record.push.destination;
        let request = ApprovalRequest {
            status: DecisionStatus::Approved,
            ..proposal(&self.record.workspace, Target::Push, destination, push)
        };
        Decided {
            request,
            message: "Shoal pushed it".to_owned(),
        }
    }
}

fn failed() -> ApprovedPushEvent {
    ApprovedPushEvent::Failed {
        failure: Failure::Failed {
            message: "it broke".to_owned(),
        },
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn begin(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code {
        state: Some(decide::FIRST),
        request_pushing: true,
        attempt: 1,
        working: true,
        ..Code::default()
    };
    Ok(())
}

fn worker_begins(code: &mut Code, _: &Picks) -> Result<()> {
    code.begun = true;
    code.decide(&Event::Worker(&ApprovedPushEvent::Begun))?;
    code.action = match decide::step(code.state()?, &code.record) {
        Step::Worker(action) => Some(action),
        Step::Decide => None,
    };
    Ok(())
}

fn worker_pushes(code: &mut Code, _: &Picks) -> Result<()> {
    let pushes = matches!(code.action, Some(ApprovedPushAction::Push { .. }));
    ensure!(pushes, "the worker was not told to push");
    if code.remote == Remote::Moved {
        code.reports(failed());
    } else {
        code.remote = Remote::Approved;
        code.approved_landed = true;
        code.reports(ApprovedPushEvent::Pushed);
    }
    Ok(())
}

fn worker_checks(code: &mut Code, _: &Picks) -> Result<()> {
    let checks = matches!(code.action, Some(ApprovedPushAction::Check { .. }));
    ensure!(checks, "the worker was not told to check");
    code.reports(match code.remote {
        Remote::Approved => ApprovedPushEvent::Pushed,
        Remote::Seen | Remote::Moved => ApprovedPushEvent::Unpushed,
    });
    Ok(())
}

fn step_fails(code: &mut Code, _: &Picks) -> Result<()> {
    code.reports(failed());
    Ok(())
}

fn report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    let (_, event) = code.report.take().context("no report to deliver")?;
    code.decide(&Event::Worker(&event))
}

fn stale_report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    code.report.take().context("no report to refuse")?;
    Ok(())
}

fn daemon_decides(code: &mut Code, _: &Picks) -> Result<()> {
    let decided = code.decided();
    code.decide(&Event::Decided(Ok(&decided)))
}

fn decision_fails(code: &mut Code, _: &Picks) -> Result<()> {
    let failure = Failure::Failed {
        message: "the PR did not open".to_owned(),
    };
    code.decide(&Event::Decided(Err(&failure)))
}

fn cancel(code: &mut Code, _: &Picks) -> Result<()> {
    code.decide(&Event::Cancel)
}

fn worker_lost(code: &mut Code, _: &Picks) -> Result<()> {
    code.decide(&Event::Lost)?;
    code.next_attempt();
    Ok(())
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    code.decide(&Event::Restarted)?;
    code.next_attempt();
    Ok(())
}

fn remote_moves(code: &mut Code, _: &Picks) -> Result<()> {
    code.remote = Remote::Moved;
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let (report, report_from) = match &code.report {
        None => (spec::Report::Nothing, 0),
        Some((from, event)) => (
            match event {
                ApprovedPushEvent::Pushed => spec::Report::Pushed,
                ApprovedPushEvent::Unpushed => spec::Report::Unpushed,
                ApprovedPushEvent::Begun | ApprovedPushEvent::Failed { .. } => {
                    spec::Report::StepFailed
                }
            },
            *from,
        ),
    };
    Spec {
        recorded: match code.state {
            None => spec::Recorded::NoPush,
            Some(ApprovedPushState::Pushing) => spec::Recorded::Pushing,
            Some(ApprovedPushState::Deciding) => spec::Recorded::Deciding,
        },
        cancelled: code.record.cancelled,
        ending: match &code.ending {
            None => spec::Ending::NotEnded,
            Some(Ending::Decided(_)) => spec::Ending::Decided,
            Some(Ending::Failed(_)) => spec::Ending::Failed,
            Some(Ending::Cancelled) => spec::Ending::Cancelled,
        },
        request_pushing: code.request_pushing,
        request_approved: code.request_approved,
        attempt: code.attempt,
        working: code.working,
        begun: code.begun,
        checking: matches!(code.action, Some(ApprovedPushAction::Check { .. })),
        report,
        report_from,
        remote: code.remote,
        approved_landed: code.approved_landed,
    }
}

#[cfg(test)]
mod tests;
