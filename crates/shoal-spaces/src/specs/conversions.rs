use anyhow::{Context, Result, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};

use crate::conversions::decide::{self, Decision, Effect, Event, Follows, GiveBack, Next};
use crate::conversions::pending::tests::{to_agent, to_chat, to_directory, to_workspace};
use crate::conversions::pending::{Pending, Restart, ToAgent, ToChat, ToDirectory, ToWorkspace};
use crate::conversions::steps::{HandoffState, Step, ToWorkspaceState};

mod spec;

use spec::{Holder, Run, Spec};

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 52] {
    [
        ("init", init),
        ("convertsToWorkspace", converts_to_workspace),
        ("creationMakesWorktree", creation_makes_worktree),
        ("preparationRecorded", preparation_recorded),
        ("openingFails", opening_fails),
        ("creationFails", creation_fails),
        ("undoBegins", undo_begins),
        ("giveBackHolds", give_back_holds),
        ("giveBackRemovesWorktree", unchanged),
        ("giveBackRestoresChat", conversion_ends),
        ("giveBackFails", give_back_fails),
        ("setupEnds", setup_ends),
        ("preparationEnds", preparation_ends),
        ("setupRetried", setup_retried),
        ("relocationBegins", relocation_begins),
        ("handOverFailsBeforeItsEnd", step_released),
        ("handOverStopsAgent", hand_over_stops_agent),
        ("handOverRecordsRestart", hand_over_records_restart),
        ("handOverEnds", hand_over_ends),
        ("convertsToChat", converts_to_chat),
        ("convertsStoppedToChat", converts_stopped_to_chat),
        ("handOffRemovesWorktree", running_agent_stops),
        ("handOffCommits", hand_off_commits),
        ("handOffEnds", restart_queued),
        ("handOffFails", conversion_ends),
        ("convertsToAgent", converts_to_agent),
        ("convertsStoppedToAgent", converts_to_agent),
        ("cancels", cancels),
        ("switchSavesTool", running_agent_stops),
        ("switchRecordsRestart", restart_recorded),
        ("switchFails", conversion_ends),
        ("switchEnds", restart_queued),
        ("restartForgets", conversion_ends),
        ("changesDirectory", changes_directory),
        ("changesStoppedDirectory", changes_stopped_directory),
        ("directoryMoveSaves", running_agent_stops),
        ("directoryMoves", restart_recorded),
        ("directoryMoveFails", conversion_ends),
        ("directoryMoveEnds", restart_queued),
        ("stopRecorded", stop_recorded),
        ("stopCarriedOut", stop_carried_out),
        ("userResumes", user_resumes),
        ("agentAdmitted", agent_works),
        ("turnEnds", turn_ends),
        ("turnStarts", agent_works),
        ("removes", space_leaves),
        ("moveTakes", move_takes),
        ("moveSweeps", move_sweeps),
        ("moveEnds", space_leaves),
        ("moveStays", move_stays),
        ("spaceReplaced", space_replaced),
        ("daemonRestarts", daemon_restarts),
    ]
}

/// The recorded conversion, and what the spec's actions read beside it.
#[derive(Debug, Clone)]
pub struct Code {
    conversion: Option<(Step, Pending)>,
    claim: Holder,
    agent: Run,
    /// The conversion's request has yet to record a preparation.
    opening: bool,
    /// The latest preparation, whose record's number its operation takes.
    preparation: i64,
    setup_failed: bool,
    /// The undo holds the workspace to remove it.
    giving_back: bool,
    /// The hand-over is a stop's, which restarts nothing.
    stop_hands_over: bool,
    /// A move, which queues it again when the space stays, stopped the agent.
    stopped_for_move: bool,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            conversion: None,
            claim: Holder::Free,
            agent: Run::Working,
            opening: false,
            preparation: 0,
            setup_failed: false,
            giving_back: false,
            stop_hands_over: false,
            stopped_for_move: false,
        }
    }
}

impl Code {
    fn start(&mut self, pending: Pending) {
        self.conversion = Some((Step::first(&pending), pending));
    }

    fn decide(&self, event: &Event<'_>) -> Option<Decision> {
        let (step, pending) = self.conversion.as_ref()?;
        Some(decide::decide(step, pending, event))
    }

    /// As `pending::change`, which a space without a conversion ignores.
    fn change(&mut self, event: &Event<'_>) {
        if let Some(decision) = self.decide(event) {
            self.apply(decision);
        }
    }

    fn apply(&mut self, decision: Decision) {
        let Some((step, pending)) = &mut self.conversion else {
            return;
        };
        if let Some(record) = decision.record {
            *pending = record;
        }
        match decision.next {
            Next::Stay => {}
            Next::Move(to) => *step = to,
            Next::Finish => self.conversion = None,
        }
    }

    /// As `pending::begin_step`; whether the step began.
    fn begin(&mut self, expected: Effect) -> bool {
        let decided = (self.decide(&Event::Proceed))
            .filter(|decision| matches!(decision.next, Next::Move(_)))
            .filter(|decision| decision.effect == Some(expected));
        let begun = decided.filter(|_| self.claim == Holder::Free);
        let begins = begun.is_some();
        if let Some(decision) = begun {
            self.apply(decision);
            self.claim = Holder::ConversionStep;
        }
        begins
    }

    fn step(&self) -> Option<Step> {
        self.conversion.as_ref().map(|(step, _)| *step)
    }

    fn agent_runs(&self) -> bool {
        matches!(self.agent, Run::Working | Run::Idle)
    }

    fn stop_agent(&mut self) {
        self.agent = Run::Stopped;
        self.stopped_for_move = false;
    }

    fn hand_over(&mut self, restarts: bool) {
        let restart = Restart {
            execution: "carried-on".into(),
            origin: None,
        };
        self.change(&Event::HandedOver(restarts.then_some(&restart)));
        if self.conversion.is_none() {
            self.claim = Holder::Free;
        }
    }

    fn start_preparation(&mut self) {
        self.preparation += 1;
        let operation = self.preparation.to_string();
        self.change(&Event::PreparationStarted(&operation));
    }

    fn undo_failed(&mut self) {
        self.change(&Event::UndoFailed);
        self.giving_back = false;
        self.claim = Holder::Free;
    }

    fn queue_restart(&mut self) -> Result<()> {
        let (_, pending) = self.conversion.as_ref().context("nothing converts")?;
        let present = self.agent != Run::Stopped;
        if decide::follows(pending, present) == Follows::Restart {
            self.agent = Run::Queued;
        }
        Ok(())
    }
}

fn unchanged(_: &mut Code, _: &Picks) -> Result<()> {
    Ok(())
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn converts_to_workspace(code: &mut Code, _: &Picks) -> Result<()> {
    code.start(Pending::Workspace(ToWorkspace {
        preparation: None,
        ..to_workspace()
    }));
    code.opening = true;
    Ok(())
}

fn creation_makes_worktree(code: &mut Code, _: &Picks) -> Result<()> {
    if !code.opening {
        code.start_preparation();
    }
    Ok(())
}

fn preparation_recorded(code: &mut Code, _: &Picks) -> Result<()> {
    code.start_preparation();
    code.opening = false;
    Ok(())
}

fn opening_fails(code: &mut Code, _: &Picks) -> Result<()> {
    code.opening = false;
    Ok(())
}

fn creation_fails(code: &mut Code, _: &Picks) -> Result<()> {
    code.opening = false;
    code.change(&Event::WorktreeFailed);
    Ok(())
}

fn undo_begins(code: &mut Code, _: &Picks) -> Result<()> {
    code.begin(Effect::GiveChatBack);
    Ok(())
}

fn give_back_holds(code: &mut Code, _: &Picks) -> Result<()> {
    match decide::give_back(code.step(), Vec::new()) {
        GiveBack::Hold if !code.giving_back => code.giving_back = true,
        GiveBack::Hold | GiveBack::Busy(_) => code.undo_failed(),
        GiveBack::TakenOver => code.claim = Holder::Free,
    }
    Ok(())
}

fn give_back_fails(code: &mut Code, _: &Picks) -> Result<()> {
    code.undo_failed();
    Ok(())
}

fn conversion_ends(code: &mut Code, _: &Picks) -> Result<()> {
    code.conversion = None;
    code.giving_back = false;
    code.claim = Holder::Free;
    Ok(())
}

fn setup_ends(code: &mut Code, picks: &Picks) -> Result<()> {
    code.setup_failed = picks.get("a")?;
    Ok(())
}

fn preparation_ends(code: &mut Code, picks: &Picks) -> Result<()> {
    let hook_fails: bool = picks.get("b")?;
    let operation = code.preparation.to_string();
    code.change(&Event::PreparationEnded {
        operation: &operation,
        hook_failure: (hook_fails && !code.setup_failed).then_some("the hook failed"),
    });
    Ok(())
}

fn setup_retried(code: &mut Code, _: &Picks) -> Result<()> {
    code.preparation += 1;
    code.change(&Event::PreparationRetried);
    Ok(())
}

fn relocation_begins(code: &mut Code, _: &Picks) -> Result<()> {
    let step = code.step().context("nothing converts")?;
    let due = match step {
        step if step.restarts() => Effect::Restart,
        Step::ToWorkspace(ToWorkspaceState::Undoing) => Effect::GiveChatBack,
        _ => Effect::HandOver,
    };
    ensure!(code.begin(due), "the relocation begins no step");
    code.stop_hands_over = false;
    Ok(())
}

fn step_released(code: &mut Code, _: &Picks) -> Result<()> {
    code.claim = Holder::Free;
    Ok(())
}

fn hand_over_stops_agent(code: &mut Code, _: &Picks) -> Result<()> {
    if code.agent_runs() || code.agent == Run::Queued {
        code.stop_agent();
    }
    Ok(())
}

fn hand_over_records_restart(code: &mut Code, _: &Picks) -> Result<()> {
    code.hand_over(!code.stop_hands_over);
    Ok(())
}

fn hand_over_ends(code: &mut Code, picks: &Picks) -> Result<()> {
    let restart_fails: bool = picks.get("a")?;
    match restart_fails {
        true => Ok(()),
        false => code.queue_restart(),
    }
}

fn converts_to_chat(code: &mut Code, _: &Picks) -> Result<()> {
    code.start(chat(false));
    Ok(())
}

fn converts_stopped_to_chat(code: &mut Code, _: &Picks) -> Result<()> {
    code.start(chat(true));
    Ok(())
}

fn chat(held: bool) -> Pending {
    Pending::Chat(ToChat { held, ..to_chat() })
}

fn running_agent_stops(code: &mut Code, _: &Picks) -> Result<()> {
    if code.agent_runs() {
        code.stop_agent();
    }
    Ok(())
}

fn hand_off_commits(code: &mut Code, _: &Picks) -> Result<()> {
    let restore_queued = code.agent == Run::Queued;
    code.change(&Event::WorkspaceReplaced { restore_queued });
    if restore_queued {
        code.stop_agent();
    }
    Ok(())
}

fn restart_queued(code: &mut Code, _: &Picks) -> Result<()> {
    code.queue_restart()
}

fn restart_recorded(code: &mut Code, _: &Picks) -> Result<()> {
    code.hand_over(true);
    Ok(())
}

fn converts_to_agent(code: &mut Code, _: &Picks) -> Result<()> {
    code.start(Pending::Agent(ToAgent {
        held: false,
        restart: None,
        ..to_agent()
    }));
    Ok(())
}

fn cancels(code: &mut Code, _: &Picks) -> Result<()> {
    code.change(&Event::Cancel);
    Ok(())
}

fn changes_directory(code: &mut Code, _: &Picks) -> Result<()> {
    code.start(directory(false));
    Ok(())
}

fn changes_stopped_directory(code: &mut Code, _: &Picks) -> Result<()> {
    code.start(directory(true));
    ensure!(code.begin(Effect::HandOver), "the move begins no step");
    Ok(())
}

fn directory(held: bool) -> Pending {
    Pending::Directory(ToDirectory {
        held,
        restart: None,
        ..to_directory()
    })
}

fn stop_recorded(code: &mut Code, _: &Picks) -> Result<()> {
    code.change(&Event::Held);
    Ok(())
}

fn stop_carried_out(code: &mut Code, _: &Picks) -> Result<()> {
    code.change(&Event::Held);
    let becomes_workspace = matches!(code.step(), Some(Step::ToWorkspace(_)));
    code.stop_hands_over = becomes_workspace && code.begin(Effect::HandOver);
    if !code.stop_hands_over {
        code.stop_agent();
    }
    Ok(())
}

fn user_resumes(code: &mut Code, _: &Picks) -> Result<()> {
    code.agent = Run::Queued;
    code.stopped_for_move = false;
    Ok(())
}

fn agent_works(code: &mut Code, _: &Picks) -> Result<()> {
    code.agent = Run::Working;
    Ok(())
}

fn turn_ends(code: &mut Code, _: &Picks) -> Result<()> {
    code.agent = Run::Idle;
    Ok(())
}

fn space_leaves(code: &mut Code, _: &Picks) -> Result<()> {
    code.conversion = None;
    code.opening = false;
    code.claim = Holder::Free;
    code.agent = Run::Away;
    code.stopped_for_move = false;
    Ok(())
}

fn move_takes(code: &mut Code, _: &Picks) -> Result<()> {
    code.claim = Holder::MoveWorker;
    if code.agent_runs() || code.agent == Run::Queued {
        code.agent = Run::Stopped;
        code.stopped_for_move = true;
    }
    Ok(())
}

fn move_sweeps(code: &mut Code, _: &Picks) -> Result<()> {
    code.claim = Holder::MoveWorker;
    Ok(())
}

fn move_stays(code: &mut Code, _: &Picks) -> Result<()> {
    code.claim = Holder::Free;
    if code.stopped_for_move {
        code.agent = Run::Queued;
        code.stopped_for_move = false;
    }
    Ok(())
}

fn space_replaced(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code {
        preparation: code.preparation,
        ..Code::default()
    };
    Ok(())
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    code.opening = false;
    code.claim = Holder::Free;
    code.giving_back = false;
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let (step, pending) = match &code.conversion {
        None => (spec::Step::NoConversion, spec::Pending::default()),
        Some((step, pending)) => (observed_step(*step), observed_pending(pending)),
    };
    Spec {
        s: spec::Conversion {
            step,
            pending,
            claim: code.claim,
            agent: code.agent,
        },
    }
}

fn observed_step(step: Step) -> spec::Step {
    use spec::WorkspaceStep as There;
    match step {
        Step::ToWorkspace(state) => spec::Step::ToWorkspace(match state {
            ToWorkspaceState::Creating => There::Creating,
            ToWorkspaceState::Preparing => There::Preparing,
            ToWorkspaceState::Prepared => There::Prepared,
            ToWorkspaceState::HandingOver => There::HandingOver,
            ToWorkspaceState::Undoing => There::Undoing,
            ToWorkspaceState::Repairing => There::Repairing,
            ToWorkspaceState::Restarting => There::RestartingThere,
        }),
        Step::ToChat(state) => spec::Step::ToChat(observed_handoff(state)),
        Step::ToAgent(state) => spec::Step::ToAgent(observed_handoff(state)),
        Step::ToDirectory(state) => spec::Step::ToDirectory(observed_handoff(state)),
    }
}

fn observed_handoff(state: HandoffState) -> spec::HandoffStep {
    match state {
        HandoffState::Waiting => spec::HandoffStep::Waiting,
        HandoffState::HandingOff => spec::HandoffStep::HandingOff,
        HandoffState::Restarting => spec::HandoffStep::Restarting,
    }
}

fn observed_pending(pending: &Pending) -> spec::Pending {
    let (preparation, hook_failed) = match pending {
        Pending::Workspace(to) => (
            (to.preparation.as_deref()).map_or(0, |operation| operation.parse().unwrap()),
            to.hook_failure.is_some(),
        ),
        _ => (0, false),
    };
    spec::Pending {
        preparation,
        hook_failed,
        held: pending.held(),
    }
}

#[cfg(test)]
mod tests;
