mod choosers;
mod plan;
mod requests;
mod tabs;
mod timeline;
mod usage;
mod work;

pub use choosers::Chooser;
pub use plan::{PlanCard, PlanStep, StepState};
pub(crate) use requests::without_space;
pub use requests::{ApprovalCard, Offered, QuestionCard, Request};
pub use tabs::ThreadTab;
pub use timeline::{Author, Content, Said, TimelineItem};
pub use usage::UsageView;
pub use work::{Detail, DetailTone, Work, WorkState};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::Space,
    space_state::{AgentStage, StartKind},
    state::{AgentState, WorkspaceState},
    subscriptions::records::{RecordKey, RecordKind, SpaceRecord},
};

use super::{
    Action, Role, removal,
    sidebar::{branch, title},
    stale_text,
    status::{Status, status},
};
use crate::{
    Model, Msg,
    effects::TerminalTarget,
    messages::PanelTab,
    model::{Draft, start_of, takes_branch},
    starts::TitledItem,
    writes::{Write, WriteId},
};

#[derive(Debug, Clone)]
pub struct ThreadView {
    pub space: SpaceId,
    pub header: Header,
    pub toolbar: Toolbar,
    pub plan: Option<PlanCard>,
    pub timeline: Vec<TimelineItem>,
    pub threads: Vec<ThreadTab>,
    pub session_lost: Option<String>,
    pub earlier: Option<EarlierSession>,
    pub usage: Option<UsageView>,
    pub requests: Vec<Request>,
    pub composer: Composer,
    pub stale: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EarlierSession {
    pub reading: bool,
    pub failure: Option<String>,
    pub read: Msg,
}

#[derive(Debug, Clone)]
pub struct Header {
    pub title: String,
    pub number: String,
    pub renaming: bool,
    pub status: Status,
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub progress: Option<String>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone)]
pub struct Toolbar {
    pub branch: Option<String>,
    pub base: Option<String>,
    pub state: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Composer {
    pub text: String,
    pub placeholder: String,
    pub send: Option<Action>,
    pub hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DraftView {
    pub project: String,
    /// The open issue or PR the thread starts on.
    pub item: Option<DraftItem>,
    pub branch: String,
    /// Whether the thread's start names a branch: its mode takes one, and
    /// it starts on no item.
    pub takes_branch: bool,
    /// The modes and agents the daemon offers the thread, once read.
    pub mode: Option<Chooser>,
    pub agent: Option<Chooser>,
    pub composer: Composer,
    pub starting: bool,
}

#[derive(Debug, Clone)]
pub struct DraftItem {
    /// How the item is named, such as `Issue #42`.
    pub label: String,
    pub title: String,
    /// What starts the thread on its repository alone, until it starts.
    pub detach: Option<Action>,
}

impl DraftItem {
    fn of(titled: &TitledItem, detach: Option<Action>) -> Self {
        Self {
            label: titled.item.label(),
            title: titled.title.clone(),
            detach,
        }
    }
}

pub(crate) fn thread(model: &Model, space: &SpaceId) -> Option<ThreadView> {
    let record = model.replica.space(space)?;
    let key = RecordKey {
        kind: RecordKind::Space,
        id: space.to_string(),
    };
    Some(ThreadView {
        space: space.clone(),
        header: header(model, record),
        toolbar: toolbar(record),
        plan: record.space.progress.as_ref().and_then(plan::card),
        timeline: timeline::items(model, space),
        threads: tabs::tabs(model, space),
        session_lost: session_lost(model, record),
        earlier: earlier_session(model, space),
        usage: (model.sessions.transcript_of(space))
            .and_then(|transcript| transcript.usage())
            .map(usage::view),
        requests: requests::requests(model, space),
        composer: composer(model, space),
        stale: (model.replica.stale(&key)).map(|stale| stale_text(stale, model.now)),
    })
}

fn earlier_session(model: &Model, space: &SpaceId) -> Option<EarlierSession> {
    let earlier = model.sessions.earlier(space)?;
    Some(EarlierSession {
        reading: earlier.reading,
        failure: earlier.failure.map(str::to_owned),
        read: Msg::ReadEarlierSession(space.clone()),
    })
}

/// Why the follow of the session of `record`'s agent is lost. A space
/// without an agent, or whose first agent has yet to run, has no session
/// to miss.
fn session_lost(model: &Model, record: &SpaceRecord) -> Option<String> {
    record.space.agent.as_ref()?;
    if awaits_first_launch(&record.space.space_state.agent) {
        return None;
    }
    (model.sessions.lost(&record.space.id)).map(str::to_owned)
}

fn awaits_first_launch(agent: &AgentStage) -> bool {
    let (AgentStage::Queued { start } | AgentStage::Starting { start }) = agent else {
        return false;
    };
    *start == StartKind::Launch
}

fn header(model: &Model, record: &SpaceRecord) -> Header {
    let space = &record.space;
    let terminal = TerminalTarget::Agent {
        space: space.id.clone(),
    };
    let mut actions = vec![Action::new("Open terminal", Msg::OpenTerminal(terminal))];
    if space.worktree().is_some() {
        actions.push(Action::new("Diff", Msg::OpenPanel(PanelTab::Diff)));
    }
    actions.push(Action::new("Pull request", Msg::OpenPanel(PanelTab::Pr)));
    actions.extend(agent_control(model, space));
    actions.extend(removal::offered(model, space));
    Header {
        title: title(model, record),
        number: format!("#{}", space.number.get()),
        renaming: model.writes.name_of(&space.id).is_some(),
        status: status(record, &model.replica),
        agent: space.agent.as_ref().map(ToString::to_string),
        mode: space.mode.as_ref().map(|mode| mode.as_str().to_owned()),
        progress: (space.progress.as_ref()).and_then(|progress| progress.status.clone()),
        actions,
    }
}

/// What interrupts the turn the agent of `space` works on, or brings its
/// stopped or failed agent back, unless either is on its way.
fn agent_control(model: &Model, space: &Space) -> Option<Action> {
    if model.writes.controls_agent_of(&space.id) {
        return None;
    }
    let id = space.id.clone();
    match &space.space_state.agent {
        AgentStage::Running {
            turn: Some(AgentState::Working),
        } => Some(Action::with_role(
            "Interrupt",
            Msg::Interrupt(id),
            Role::Destructive,
        )),
        AgentStage::Stopped { .. } | AgentStage::Failed => {
            Some(Action::new("Resume", Msg::Resume(id)))
        }
        _ => None,
    }
}

fn toolbar(record: &SpaceRecord) -> Toolbar {
    let worktree = record.space.worktree();
    let state = worktree
        .filter(|tree| tree.state != WorkspaceState::Ready)
        .map(|tree| match &tree.error {
            Some(error) => format!("{}: {error}", tree.state.as_str()),
            None => tree.state.as_str().to_owned(),
        });
    Toolbar {
        branch: branch(record),
        base: (worktree.and_then(|tree| tree.base_worktree.as_ref())).map(|base| {
            let base = &base.worktree;
            (base.branch.as_ref()).map_or_else(|| base.label(), ToString::to_string)
        }),
        state,
    }
}

fn composer(model: &Model, space: &SpaceId) -> Composer {
    let text = model.ui.composers.get(space).cloned().unwrap_or_default();
    let send = (!text.trim().is_empty())
        .then(|| Action::with_role("Send", Msg::SubmitComposer, Role::Primary));
    Composer {
        text,
        placeholder: "Message the agent".to_owned(),
        send,
        hint: None,
    }
}

pub(crate) fn draft(model: &Model, draft: &Draft) -> DraftView {
    let choices = model.ui.loads.starts.get(&draft.of());
    let send = start_of(draft, choices)
        .map(|_| Action::with_role("Start", Msg::SubmitComposer, Role::Primary));
    let detach = Action::new("Start without it", Msg::DetachItem);
    let placeholder = match draft.item {
        Some(_) => "Anything to add to what it says? Optional.",
        None => "What should the agent do?",
    };
    DraftView {
        project: project_name(model, &draft.repository),
        item: (draft.item.as_ref()).map(|titled| DraftItem::of(titled, Some(detach))),
        branch: draft.branch.clone(),
        takes_branch: takes_branch(draft, choices),
        mode: choices.and_then(|choices| choosers::mode(choices, draft)),
        agent: choices.and_then(|choices| choosers::agent(choices, draft)),
        composer: Composer {
            text: draft.task.clone(),
            placeholder: placeholder.to_owned(),
            send,
            hint: None,
        },
        starting: false,
    }
}

pub(crate) fn starting(model: &Model, id: WriteId) -> Option<DraftView> {
    let pending = model.writes.pending().find(|pending| pending.id == id)?;
    let Write::Start(start) = &pending.write else {
        return None;
    };
    Some(DraftView {
        project: project_name(model, &start.repository),
        item: (start.item.as_ref()).map(|titled| DraftItem::of(titled, None)),
        branch: start.branch.clone().unwrap_or_default(),
        takes_branch: start.branch.is_some(),
        mode: None,
        agent: None,
        composer: Composer {
            text: start.task.clone(),
            placeholder: String::new(),
            send: None,
            hint: Some("Starting".to_owned()),
        },
        starting: true,
    })
}

fn project_name(model: &Model, repository: &shoal_ids::repository_ids::RepositoryId) -> String {
    (model.replica.repositories())
        .find(|candidate| candidate.id == *repository)
        .map(|found| found.display_name().to_owned())
        .unwrap_or_else(|| repository.to_string())
}

#[cfg(test)]
mod tests;
