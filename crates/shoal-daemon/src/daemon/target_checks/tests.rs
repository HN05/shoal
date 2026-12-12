use super::*;
use shoal_protocol::{
    agent_ends::EndCause,
    model::{PreparationWait, Space},
    space_state::{AgentStage, SpaceSnapshot, SpaceState, StartKind},
    state::{AgentState, WorkspaceState},
    test_support,
    time::UnixTime,
    transfer::MovePhase,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    presence: String,
    agent: String,
    chat: bool,
    work: Option<bool>,
    held: bool,
    waiting: bool,
    blocked: bool,
    stopped: bool,
    recovery: bool,
    expected: BTreeMap<String, bool>,
}

fn agent(tag: &str) -> AgentStage {
    use AgentStage::*;
    let running = |turn| Running { turn: Some(turn) };
    match tag {
        "NoAgent" => None,
        "LaunchQueued" => Queued {
            start: StartKind::Launch,
        },
        "LaunchStarting" => Starting {
            start: StartKind::Launch,
        },
        "RestoreQueued" => Queued {
            start: StartKind::Restore,
        },
        "RestoreStarting" => Starting {
            start: StartKind::Restore,
        },
        "LaunchFailed" => Failed,
        "Idle" => running(AgentState::Idle),
        "Working" => running(AgentState::Working),
        "Waiting" => running(AgentState::Waiting),
        "Unknown" => Unknown,
        "Restarting" => Restarting,
        "Stopped" => Stopped {
            cause: Option::None,
        },
        "Asleep" => Asleep {
            cause: EndCause::IdleSleep,
        },
        _ => panic!("unmapped agent {tag}"),
    }
}

impl Probe {
    fn space(&self) -> Option<Space> {
        let path = Path::new("/work");
        let state = match self.presence.as_str() {
            "Absent" | "Removed" => return None,
            "Ready" | "Moving" => WorkspaceState::Ready,
            "Failed" => WorkspaceState::Failed,
            "AwaitingBlockers" | "SettingUp" => WorkspaceState::Preparing,
            "Busy" => WorkspaceState::Updating,
            "Restoring" => WorkspaceState::Restoring,
            "Removing" => WorkspaceState::Removing,
            tag => panic!("unmapped presence {tag}"),
        };
        let mut space = if self.chat {
            test_support::chat("chat", None, "chat", path)
        } else {
            let mut workspace = test_support::workspace("w", "r", "work", path);
            workspace.state = state;
            if self.presence == "AwaitingBlockers" {
                workspace.preparation_waits = Some(if self.stopped {
                    PreparationWait::Stopped
                } else {
                    PreparationWait::Blockers {
                        blocked_by: vec!["work".into()],
                    }
                });
            }
            Space::from(workspace)
        };
        let mut snapshot = SpaceSnapshot::workspace(state);
        snapshot.moving = (self.presence == "Moving").then_some(MovePhase::Packing);
        snapshot.blocked = self.blocked;
        snapshot.claims.held = self.held;
        snapshot.claims.waiting_thread = self.waiting;
        snapshot.claims.queued_launch =
            matches!(self.agent.as_str(), "LaunchQueued" | "LaunchStarting");
        snapshot.agent.recovery = self.recovery;
        snapshot.completion = self.work.map(|cleanup| shoal_protocol::model::Completion {
            cleanup,
            ..test_support::completion()
        });
        space.completion = snapshot.completion.clone();
        space.space_state = SpaceState::of(&snapshot);
        space.space_state.agent = agent(&self.agent);
        Some(space)
    }

    fn actual(&self) -> BTreeMap<String, bool> {
        let space = self.space();
        let restored = self.presence != "Absent"
            && lifecycle::restore(UnixTime::MAX, space.is_some(), UnixTime::EPOCH)
                == lifecycle::RestoreStatus::Available;
        let mut actual = BTreeMap::from([
            ("restore".to_owned(), restored),
            (
                "cleanupDue".to_owned(),
                space
                    .as_ref()
                    .is_some_and(|space| cleanup::completion_due(&space.space_state)),
            ),
        ]);
        let busy = space
            .as_ref()
            .filter(|_| self.presence == "SettingUp")
            .map(|space| space.id.clone());
        let facts = Facts {
            busy: Some(busy.into_iter().collect()),
            ..Facts::default()
        };
        let done = |cleanup| TargetCheck::Completion(CompletionEvent::Mark { cleanup });
        let checks = [
            ("done", done(false)),
            ("doneCleanup", done(true)),
            ("undoDone", TargetCheck::Completion(CompletionEvent::Undo)),
            ("reserve", TargetCheck::SettledWorkspace),
            ("remove", TargetCheck::Lifecycle(LifecycleEvent::Remove)),
            (
                "moveStarts",
                TargetCheck::Lifecycle(LifecycleEvent::Move { again: false }),
            ),
            ("userStops", TargetCheck::Agent(AgentEvent::Stop)),
            ("userResumes", TargetCheck::Agent(AgentEvent::Resume)),
            ("restartBegins", TargetCheck::Agent(AgentEvent::Restart)),
            ("idle", TargetCheck::Agent(AgentEvent::IdleSleep)),
            (
                "makingRoom",
                TargetCheck::Agent(AgentEvent::ProtectBetweenTurns),
            ),
            ("runSetup", TargetCheck::SetupWorkspace),
        ];
        for (name, check) in checks {
            let accepted = space
                .as_ref()
                .is_some_and(|space| matches!(facts.judge(check, space), Verdict::Accepted));
            actual.insert(name.to_owned(), accepted);
        }
        actual
    }
}

#[test]
fn guards_agree_on_permitted_and_refused_events() {
    let cases = include_str!("../../../specs/space_guards.json");
    let probes: Vec<Probe> = serde_json::from_str(cases).unwrap();
    let mut outcomes = BTreeMap::<_, BTreeSet<_>>::new();
    for probe in &probes {
        assert_eq!(probe.actual(), probe.expected, "{probe:?}");
        for (event, expected) in &probe.expected {
            outcomes.entry(event).or_default().insert(*expected);
        }
    }
    assert!(!outcomes.is_empty());
    for (event, seen) in outcomes {
        assert_eq!(seen.len(), 2, "{event}: {seen:?}");
    }
}
