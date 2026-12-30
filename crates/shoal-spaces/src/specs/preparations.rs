use anyhow::{Context, Result, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_protocol::protocol::operations::preparation::PreparationEvent;
use shoal_protocol::protocol::operations::{Failure, Preparation};

use crate::preparations::decide::{self, Decision, Ending, Event, Facts, Next};
use crate::preparations::record::{PreparationRecord, PreparationState};
use crate::preparations::tests::{launch, nothing, record};

mod spec;

use spec::Spec;

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 19] {
    [
        ("init", init),
        ("begin", begin),
        ("worktreeCreated", worktree_created),
        ("workspaceSetUp", workspace_set_up),
        ("prLinked", pr_linked),
        ("hookRan", hook_ran),
        ("agentQueued", agent_queued),
        ("agentDeferred", agent_deferred),
        ("stepFails", step_fails),
        ("workspaceGoes", workspace_goes),
        ("removalReserves", removal_reserves),
        ("removalGivesUp", removal_gives_up),
        ("removalDeletes", removal_deletes),
        ("reportArrives", report_arrives),
        ("staleReportArrives", stale_report_arrives),
        ("cancel", cancel),
        ("daemonRestarts", daemon_restarts),
        ("workerLost", worker_lost),
        ("workerReplaced", worker_replaced),
    ]
}

#[derive(Debug, Clone)]
pub struct Code {
    state: Option<PreparationState>,
    record: PreparationRecord,
    ending: Option<Ending>,
    working: bool,
    workers: u64,
    report: Option<(Option<PreparationState>, PreparationEvent)>,
    stale: Option<(String, PreparationEvent)>,
    pending: bool,
    ready: bool,
    linked: bool,
    hooks: i64,
    queued: i64,
    deferred: bool,
    gone: bool,
    removal: spec::Removal,
    faults: i64,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            state: None,
            record: record(nothing()),
            ending: None,
            working: false,
            workers: 0,
            report: None,
            stale: None,
            pending: false,
            ready: false,
            linked: false,
            hooks: 0,
            queued: 0,
            deferred: false,
            gone: false,
            removal: spec::Removal::Nothing,
            faults: 0,
        }
    }
}

impl Code {
    fn state(&self) -> Result<PreparationState> {
        self.state.context("no preparation runs")
    }

    fn decide(&mut self, event: &Event<'_>) -> Result<()> {
        let workspace = (!self.gone).then_some(Facts {
            pending: self.pending,
            ready: self.ready,
        });
        let decision = decide::decide(self.state()?, &self.record, event, workspace)?;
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

    fn start_worker(&mut self) {
        self.workers += 1;
        self.record.worker = Some(format!("preparation/{}", self.workers));
        self.working = true;
        self.report = Some((None, PreparationEvent::Begun));
    }

    fn leave_worker(&mut self) {
        let worker = self.record.worker.clone().unwrap_or_default();
        self.stale = (self.report.take()).map(|(_, event)| (worker, event));
        self.working = false;
    }

    fn recover(&mut self, loss: &Event<'_>) -> Result<()> {
        self.decide(loss)?;
        if self.state.is_some() {
            self.start_worker();
        }
        Ok(())
    }

    fn agent_taken(&self) -> bool {
        self.queued > 0
    }

    fn took(&mut self) -> Result<()> {
        let state = self.state()?;
        let step = decide::step_of(state).context("the preparation has yet to begin")?;
        let done = PreparationEvent::Done { step, agent: None };
        self.report = Some((Some(state), done));
        Ok(())
    }

    fn failed(&mut self, message: &str) -> Result<()> {
        let state = self.state()?;
        let step = decide::step_of(state).context("the preparation has yet to begin")?;
        let failure = Failure::Failed {
            message: message.to_owned(),
        };
        self.report = Some((Some(state), PreparationEvent::Failed { step, failure }));
        Ok(())
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn begin(code: &mut Code, picks: &Picks) -> Result<()> {
    let asked = |name: &str| picks.get::<bool>(name);
    let steps = Preparation {
        setup: asked("setup")?,
        post_setup: asked("hook")?,
        pr: asked("links")?.then(|| "7".parse().unwrap()),
        agent: asked("queues")?.then(launch).flatten(),
        waiting: asked("waits")?.then(launch).flatten(),
    };
    *code = Code {
        state: Some(PreparationState::Starting),
        record: record(steps),
        pending: asked("isPending")?,
        ready: asked("isReady")?,
        faults: 3,
        ..Code::default()
    };
    code.start_worker();
    Ok(())
}

fn worktree_created(code: &mut Code, picks: &Picks) -> Result<()> {
    if code.pending {
        code.ready = picks.get("readyAtOnce")?;
    }
    code.pending = false;
    code.took()
}

fn workspace_set_up(code: &mut Code, _: &Picks) -> Result<()> {
    code.ready = true;
    code.took()
}

fn pr_linked(code: &mut Code, _: &Picks) -> Result<()> {
    code.linked = true;
    code.took()
}

fn hook_ran(code: &mut Code, _: &Picks) -> Result<()> {
    code.hooks += 1;
    code.took()
}

fn agent_queued(code: &mut Code, _: &Picks) -> Result<()> {
    code.queued += 1;
    code.took()
}

fn agent_deferred(code: &mut Code, _: &Picks) -> Result<()> {
    code.deferred = true;
    code.took()
}

fn step_fails(code: &mut Code, _: &Picks) -> Result<()> {
    if !code.gone && code.removal == spec::Removal::Nothing {
        code.faults -= 1;
    }
    code.failed("it broke")
}

fn workspace_goes(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    code.gone = true;
    Ok(())
}

fn removal_reserves(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    code.removal = spec::Removal::Reserved;
    Ok(())
}

fn removal_gives_up(code: &mut Code, _: &Picks) -> Result<()> {
    code.removal = spec::Removal::Nothing;
    Ok(())
}

/// The preparation's record goes with the space's, so the worker's next report
/// is refused and its recovery finds neither record.
fn removal_deletes(code: &mut Code, _: &Picks) -> Result<()> {
    code.removal = spec::Removal::Deleted;
    if code.state.take().is_some() {
        let failure = decide::unrecorded("preparation/1", decide::Subject::Removed(None));
        code.ending = Some(Ending::Failed(failure));
    }
    code.working = false;
    code.report = None;
    Ok(())
}

/// Waits for a removal that reserves the workspace, as `step_preparation`
/// and the recovery of a lost worker do.
fn waits_for_no_removal(code: &Code) -> Result<()> {
    ensure!(
        code.removal != spec::Removal::Reserved,
        "the preparation decided while a removal reserved its workspace"
    );
    Ok(())
}

fn report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    waits_for_no_removal(code)?;
    let (_, event) = code.report.take().context("no report to deliver")?;
    let worker = code.record.worker.as_deref().unwrap_or_default();
    ensure!(
        decide::carries(&code.record, worker),
        "the preparation refuses its worker {worker}"
    );
    code.decide(&Event::Worker(&event))
}

fn stale_report_arrives(code: &mut Code, _: &Picks) -> Result<()> {
    let (worker, _) = code.stale.take().context("no stale report to deliver")?;
    // An ended preparation keeps no record. The registry revokes a lost
    // worker's token before the record names its replacement, so only the
    // record of a preparation with a worker has to refuse the report.
    let refused_before_the_record = code.state.is_none() || !code.working;
    ensure!(
        refused_before_the_record || !decide::carries(&code.record, &worker),
        "the preparation takes the report of the worker {worker} it replaced"
    );
    Ok(())
}

fn cancel(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    code.decide(&Event::Cancel)
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    if code.removal == spec::Removal::Reserved {
        code.removal = spec::Removal::Nothing;
    }
    if code.working {
        code.leave_worker();
    }
    let agent_taken = code.agent_taken();
    code.recover(&Event::Restarted { agent_taken })
}

fn worker_lost(code: &mut Code, _: &Picks) -> Result<()> {
    code.faults -= 1;
    code.leave_worker();
    Ok(())
}

fn worker_replaced(code: &mut Code, _: &Picks) -> Result<()> {
    waits_for_no_removal(code)?;
    let agent_taken = code.agent_taken();
    code.recover(&Event::Lost { agent_taken })
}

fn observe(code: &Code) -> Spec {
    let (report, reported_at) = match &code.report {
        None => (spec::Report::Nothing, None),
        Some((state, event)) => (spec_report(event), *state),
    };
    let steps = &code.record.steps;
    Spec {
        recorded: recorded(code.state),
        plan: spec::Plan {
            setup: steps.setup,
            links: steps.pr.is_some(),
            hook: steps.post_setup,
            queues: steps.agent.is_some(),
            waits: steps.waiting.is_some(),
        },
        cancelled: code.record.cancelled,
        failure: code.record.failure.is_some(),
        resumed: code.record.resumed,
        ending: match &code.ending {
            None => spec::Ending::NotEnded,
            Some(Ending::Prepared) => spec::Ending::Prepared,
            Some(Ending::Failed(Failure::Removed { .. })) => spec::Ending::Removed,
            Some(Ending::Failed(_)) => spec::Ending::Failed,
        },
        working: code.working,
        report,
        reported_at: recorded(reported_at),
        stale: (code.stale.as_ref()).map_or(spec::Report::Nothing, |(_, event)| spec_report(event)),
        pending: code.pending,
        ready: code.ready,
        linked: code.linked,
        hooks: code.hooks,
        queued: code.queued,
        deferred: code.deferred,
        gone: code.gone,
        removal: code.removal,
        faults: code.faults,
    }
}

fn spec_report(event: &PreparationEvent) -> spec::Report {
    match event {
        PreparationEvent::Begun => spec::Report::Began,
        PreparationEvent::Done { .. } => spec::Report::Did,
        PreparationEvent::Failed { .. } => spec::Report::StepFailed,
    }
}

fn recorded(state: Option<PreparationState>) -> spec::Recorded {
    match state {
        None => spec::Recorded::NoPreparation,
        Some(PreparationState::Starting) => spec::Recorded::Starting,
        Some(PreparationState::Creating) => spec::Recorded::Creating,
        Some(PreparationState::SettingUp) => spec::Recorded::SettingUp,
        Some(PreparationState::Linking) => spec::Recorded::Linking,
        Some(PreparationState::RunningHook) => spec::Recorded::RunningHook,
        Some(PreparationState::Queuing) => spec::Recorded::Queuing,
        Some(PreparationState::Deferring) => spec::Recorded::Deferring,
    }
}

#[cfg(test)]
mod tests;
