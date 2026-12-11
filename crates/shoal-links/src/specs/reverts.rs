//! Replays the traces of `specs/reverts.qnt` against the decisions of a
//! revert. The replay plays the worker, the workspace and the forge: each
//! step it takes succeeds, and its report reaches the decisions when the
//! spec delivers it.
use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_forge_types::items::item::{Item, ItemState, Opened};
use shoal_forge_types::items::link::ItemKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::revert::{RevertEvent, RevertStep};

use crate::revert::decide::{self, Decision, Ending, Event, Next};
use crate::revert::record::{RevertRecord, RevertState};
use crate::revert::tests::{forge_revert, git_revert};

mod spec;

use spec::Spec;

/// The replay of the spec's traces.
pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

/// Each of the spec's actions, by name.
pub fn actions() -> [(&'static str, Action<Code>); 15] {
    [
        ("init", init),
        ("begin", begin),
        ("forgeReverts", forge_reverts),
        ("workspaceCreated", workspace_created),
        (
            "creationFailsAfterRecording",
            creation_fails_after_recording,
        ),
        ("workspacePrepared", workspace_prepared),
        ("mergeReverted", merge_reverted),
        ("prOpened", pr_opened),
        ("workspaceFinished", workspace_finished),
        ("workspaceRemoved", workspace_removed),
        ("stepFails", step_fails),
        ("reportDecided", report_arrives),
        ("reportIgnored", report_arrives),
        ("cancel", cancel),
        ("daemonRestarts", daemon_restarts),
    ]
}

/// A revert's record, with the worker, the workspace and the forge the
/// replay plays.
#[derive(Debug, Clone)]
pub struct Code {
    /// Where the revert stands; none once it ended.
    state: Option<RevertState>,
    record: RevertRecord,
    ending: Option<Ending>,
    working: bool,
    /// The worker's report of the step of the state it names.
    report: Option<(RevertState, RevertEvent)>,
    workspaces: i64,
    committed: bool,
    prs: i64,
    done: bool,
    asked: i64,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            state: None,
            record: forge_revert(),
            ending: None,
            working: false,
            report: None,
            workspaces: 0,
            committed: false,
            prs: 0,
            done: false,
            asked: 0,
        }
    }
}

/// The workspace the creation makes.
fn workspace() -> SpaceId {
    SpaceId::from("revert-4")
}

fn opened() -> OpenOutcome {
    OpenOutcome::Opened(Box::new(Opened {
        item: Item {
            kind: ItemKind::Pr,
            number: 9,
            url: "https://forge.example/team/repo/pulls/9".parse().unwrap(),
            title: "Revert \"Fix\"".to_owned(),
            state: ItemState::Open,
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            pr: None,
        },
        created: true,
        linked: true,
        warnings: Vec::new(),
        blockers: Vec::new(),
    }))
}

impl Code {
    fn state(&self) -> Result<RevertState> {
        self.state.context("no revert runs")
    }

    /// Apply what `event` decides, and end the worker with the revert.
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
            }
        }
    }

    /// The worker took the step of the state the revert stands at, which
    /// `event` reports.
    fn took(&mut self, event: RevertEvent) -> Result<()> {
        self.report = Some((self.state()?, event));
        Ok(())
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn begin(code: &mut Code, picks: &Picks) -> Result<()> {
    let record = match picks.get::<bool>("withGit")? {
        true => git_revert(),
        false => forge_revert(),
    };
    *code = Code {
        state: Some(decide::first(&record)),
        record,
        working: true,
        ..Code::default()
    };
    Ok(())
}

fn forge_reverts(code: &mut Code, _: &Picks) -> Result<()> {
    code.asked += 1;
    code.prs += 1;
    code.took(RevertEvent::Opened { outcome: opened() })
}

fn workspace_created(code: &mut Code, _: &Picks) -> Result<()> {
    code.workspaces += 1;
    code.took(RevertEvent::Created {
        workspace: workspace(),
    })
}

fn creation_fails_after_recording(code: &mut Code, _: &Picks) -> Result<()> {
    code.workspaces += 1;
    code.took(RevertEvent::Failed {
        step: RevertStep::Create,
        message: "no preparation".to_owned(),
    })
}

fn workspace_prepared(code: &mut Code, _: &Picks) -> Result<()> {
    let start = "0123456789abcdef0123456789abcdef01234567".into();
    code.took(RevertEvent::Prepared { start })
}

fn merge_reverted(code: &mut Code, _: &Picks) -> Result<()> {
    code.committed = true;
    code.took(RevertEvent::Reverted)
}

fn pr_opened(code: &mut Code, _: &Picks) -> Result<()> {
    code.prs = code.prs.max(1);
    code.took(RevertEvent::Opened { outcome: opened() })
}

fn workspace_finished(code: &mut Code, _: &Picks) -> Result<()> {
    code.done = true;
    code.took(RevertEvent::Finished)
}

fn workspace_removed(code: &mut Code, _: &Picks) -> Result<()> {
    code.workspaces = 0;
    code.committed = false;
    code.took(RevertEvent::Removed)
}

fn step_fails(code: &mut Code, _: &Picks) -> Result<()> {
    let step: RevertStep = decide::step_of(code.state()?);
    code.took(RevertEvent::Failed {
        step,
        message: "it broke".to_owned(),
    })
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
    let created = workspace();
    let cut_off = code.state == Some(RevertState::Creating) && code.workspaces > 0;
    let event = Event::Restarted {
        created: cut_off.then_some(&created),
    };
    code.working = true;
    code.decide(&event)
}

/// The spec's state that `code` stands for.
fn observe(code: &Code) -> Spec {
    let (report, reported_at) = match &code.report {
        None => (spec::Report::Nothing, spec::Recorded::NoRevert),
        Some((state, RevertEvent::Failed { .. })) => {
            (spec::Report::StepFailed, recorded(Some(*state)))
        }
        Some((state, _)) => (spec::Report::Did, recorded(Some(*state))),
    };
    Spec {
        recorded: recorded(code.state),
        knows_workspace: code.record.workspace.is_some(),
        cancelled: code.record.cancelled,
        failure: code.record.failure.is_some(),
        resumed: code.record.resumed,
        ending: match &code.ending {
            None => spec::Ending::NotEnded,
            Some(Ending::Opened { .. }) => spec::Ending::Opened,
            Some(Ending::Failed { .. }) => spec::Ending::Failed,
            Some(Ending::Unopened { .. }) => spec::Ending::Unopened,
            Some(Ending::Cancelled) => spec::Ending::Cancelled,
        },
        working: code.working,
        report,
        reported_at,
        git: code.record.git.is_some(),
        workspaces: code.workspaces,
        committed: code.committed,
        prs: code.prs,
        done: code.done,
        asked: code.asked,
    }
}

fn recorded(state: Option<RevertState>) -> spec::Recorded {
    match state {
        None => spec::Recorded::NoRevert,
        Some(RevertState::Asking) => spec::Recorded::Asking,
        Some(RevertState::Creating) => spec::Recorded::Creating,
        Some(RevertState::Preparing) => spec::Recorded::Preparing,
        Some(RevertState::Reverting) => spec::Recorded::Reverting,
        Some(RevertState::Opening) => spec::Recorded::Opening,
        Some(RevertState::Finishing) => spec::Recorded::Finishing,
        Some(RevertState::Removing) => spec::Recorded::Removing,
    }
}

#[cfg(test)]
mod tests;
