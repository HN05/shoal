use std::path::Path;

use crate::model::{AgentStatus, Asleep, QueueEntry, ReviewMark, Space, Workspace};
use crate::progress::{Progress, RecordedBlocker};
use crate::space_state::{AgentRecords, PendingStart, SpaceSnapshot, SpaceState, StartKind};
use crate::state::{AgentState, BlockerKind, ExecutionState, QueueState, Sleep, WorkspaceState};
use crate::time::UnixTime;

pub struct Sample {
    pub name: &'static str,
    pub space: Space,
    pub queued: Option<QueueEntry>,
}

pub fn samples() -> Vec<Sample> {
    let workspaces = [
        ("preparing", workspace(WorkspaceState::Preparing)),
        ("failed setup", workspace(WorkspaceState::Failed)),
        ("removing", workspace(WorkspaceState::Removing)),
        ("working", working(AgentState::Working)),
        ("needs input", working(AgentState::Waiting)),
        ("waiting", working(AgentState::Idle)),
        ("idle asleep", Recorded::sleeping(working(AgentState::Idle))),
        (
            "stopped asleep",
            asleep(SpaceSnapshot::workspace(WorkspaceState::Ready)),
        ),
        ("ready", Recorded::marked(working(AgentState::Idle))),
        ("blocked", Recorded::blocked(working(AgentState::Idle))),
        ("finished", Recorded::done(working(AgentState::Idle))),
        (
            "stopped",
            saved(SpaceSnapshot::workspace(WorkspaceState::Ready)),
        ),
        (
            "stopped done",
            Recorded::done(saved(SpaceSnapshot::workspace(WorkspaceState::Ready))),
        ),
        ("process running", executions(ExecutionState::Running)),
        ("unconfirmed", executions(ExecutionState::Unknown)),
        ("parent working", coordinated(AgentState::Working)),
        ("parent idle", coordinated(AgentState::Idle)),
        ("inactive", workspace(WorkspaceState::Ready)),
        ("queued", queued(QueueState::Queued)),
        ("starting", queued(QueueState::Starting)),
    ];
    let chats = [
        ("chat working", chat_working(AgentState::Working)),
        (
            "chat ready",
            Recorded::marked(chat_working(AgentState::Idle)),
        ),
        ("chat done", Recorded::done(chat_working(AgentState::Idle))),
        ("chat needs input", chat_working(AgentState::Waiting)),
        ("chat stopped", saved(SpaceSnapshot::chat())),
        (
            "chat finished",
            Recorded::done(saved(SpaceSnapshot::chat())),
        ),
        (
            "chat blocked",
            Recorded::blocked(saved(SpaceSnapshot::chat())),
        ),
        ("chat asleep", asleep(SpaceSnapshot::chat())),
    ];
    (workspaces.into_iter().chain(chats))
        .enumerate()
        .map(|(index, (name, recorded))| recorded.sample(name, index + 1))
        .collect()
}

pub fn spaces(samples: &[Sample]) -> (Vec<Workspace>, Vec<Space>) {
    let (mut workspaces, mut chats) = (Vec::new(), Vec::new());
    for sample in samples {
        match sample.space.to_workspace() {
            Some(workspace) => workspaces.push(workspace),
            None => chats.push(sample.space.clone()),
        }
    }
    (workspaces, chats)
}

pub fn running(turn: Option<AgentState>) -> SpaceSnapshot {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    snapshot.agent.executions = vec![ExecutionState::Running];
    snapshot.agent.turn = turn;
    snapshot
}

pub fn chat(runs: bool) -> SpaceSnapshot {
    let mut snapshot = SpaceSnapshot::chat();
    if runs {
        snapshot.agent.executions = vec![ExecutionState::Running];
    }
    snapshot
}

pub fn stopped() -> SpaceSnapshot {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    snapshot.agent.recovery = true;
    snapshot
}

pub fn done(mut snapshot: SpaceSnapshot) -> SpaceSnapshot {
    snapshot.completion = Some(super::completion());
    snapshot
}

#[derive(Clone)]
struct Recorded {
    snapshot: SpaceSnapshot,
    marked: bool,
    sleep: Option<Sleep>,
    coordinator: Option<AgentState>,
}

impl Recorded {
    fn sleeping(self) -> Self {
        Self {
            sleep: Some(Sleep::Turn),
            ..self
        }
    }

    fn marked(self) -> Self {
        Self {
            marked: true,
            ..self
        }
    }

    fn blocked(mut self) -> Self {
        self.snapshot.blocked = true;
        self
    }

    fn done(self) -> Self {
        Self {
            snapshot: done(self.snapshot),
            ..self
        }
    }

    fn sample(self, name: &'static str, number: usize) -> Sample {
        let snapshot = &self.snapshot;
        let agent = &snapshot.agent;
        let id = format!("s{number}");
        let mut space = match snapshot.worktree {
            Some(state) => {
                let path = Path::new("/work").join(&id);
                let mut workspace = super::workspace(&id, "repo", &id, &path);
                workspace.repository.worktree.state = state;
                Space::from(workspace)
            }
            None => super::chat(&id, Some("repo"), "chat", Path::new("/repo")),
        };
        space.number = u32::try_from(number).unwrap().into();
        space.name = name.into();
        space.agent_state = agent.turn.map(|state| AgentStatus {
            state,
            since: UnixTime::EPOCH,
            prompt_cache_expires_at: None,
        });
        space.asleep = agent.asleep.clone();
        space.completion = snapshot.completion.clone();
        space.progress = snapshot.blocked.then(blocking_progress);
        space.coordinator_state = self.coordinator;
        space.sleep = self.sleep;
        space.review = (self.marked.then(mark)).into_iter().collect();
        space.space_state = SpaceState::of(snapshot);
        let queued = (agent.queued).map(|pending| queue_entry(&space, pending.state));
        Sample {
            name,
            space,
            queued,
        }
    }
}

fn recorded(snapshot: SpaceSnapshot) -> Recorded {
    Recorded {
        snapshot,
        marked: false,
        sleep: None,
        coordinator: None,
    }
}

fn workspace(state: WorkspaceState) -> Recorded {
    recorded(SpaceSnapshot::workspace(state))
}

fn executions(state: ExecutionState) -> Recorded {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    snapshot.agent.executions = vec![state];
    recorded(snapshot)
}

fn working(turn: AgentState) -> Recorded {
    recorded(running(Some(turn)))
}

fn chat_working(turn: AgentState) -> Recorded {
    let mut snapshot = SpaceSnapshot::chat();
    snapshot.agent.executions = vec![ExecutionState::Running];
    snapshot.agent.turn = Some(turn);
    recorded(snapshot)
}

fn saved(mut snapshot: SpaceSnapshot) -> Recorded {
    snapshot.agent.recovery = true;
    recorded(snapshot)
}

fn asleep(mut snapshot: SpaceSnapshot) -> Recorded {
    snapshot.agent.recovery = true;
    snapshot.agent.asleep = Some(Asleep::new(crate::agent_ends::EndCause::IdleSleep, true));
    recorded(snapshot)
}

fn coordinated(turn: AgentState) -> Recorded {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    snapshot.claims.above = vec![AgentRecords {
        executions: vec![ExecutionState::Running],
        turn: Some(turn),
        ..AgentRecords::default()
    }];
    Recorded {
        coordinator: Some(turn),
        ..recorded(snapshot)
    }
}

fn queued(state: QueueState) -> Recorded {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    snapshot.agent.queued = Some(PendingStart {
        kind: StartKind::Launch,
        state,
    });
    snapshot.claims.queued_launch = true;
    recorded(snapshot)
}

fn queue_entry(space: &Space, state: QueueState) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": format!("entry-{}", space.id), "kind": "launch", "repository_id": "repo",
        "name": space.name, "agent": "claude", "state": state,
        "position": (state == QueueState::Queued).then_some(1),
        "created_at": 0, "space_id": space.id,
    }))
    .unwrap()
}

fn blocking_progress() -> Progress {
    Progress {
        status: None,
        steps: Vec::new(),
        current: None,
        blockers: vec![RecordedBlocker {
            kind: BlockerKind::Issue,
            target: "https://forge.example/o/r/issues/1".into(),
            name: "https://forge.example/o/r/issues/1".into(),
            reason: "Needs it".into(),
            lookup_failed: None,
            recorded: None,
        }],
        updated_at: UnixTime::EPOCH,
    }
}

fn mark() -> ReviewMark {
    ReviewMark {
        kind: None,
        url: None,
        created_at: UnixTime::EPOCH,
        warnings: Vec::new(),
    }
}
