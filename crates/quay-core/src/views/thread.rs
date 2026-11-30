//! The thread view: a space with its agent's session, and the draft of a
//! new one.
mod plan;
mod requests;
mod timeline;

pub use plan::{PlanCard, PlanStep, StepState};
pub use requests::{ApprovalCard, QuestionCard, Request};
pub use timeline::{Author, TimelineItem};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::SpaceKind,
    subscriptions::records::{RecordKey, RecordKind, SpaceRecord},
};

use super::{
    Action, Role,
    sidebar::{branch, title},
    stale_text,
    status::{Status, status},
};
use crate::{
    Model, Msg,
    effects::TerminalTarget,
    messages::PanelTab,
    model::{Draft, start_of},
    writes::{Write, WriteId},
};

#[derive(Debug, Clone)]
pub struct ThreadView {
    pub space: SpaceId,
    pub header: Header,
    pub toolbar: Toolbar,
    /// The agent's plan, while it reports steps.
    pub plan: Option<PlanCard>,
    /// What was said, oldest first; pending items last.
    pub timeline: Vec<TimelineItem>,
    /// What waits for the user, shown above the composer.
    pub requests: Vec<Request>,
    pub composer: Composer,
    /// Why the record may be out of date.
    pub stale: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Header {
    pub title: String,
    /// The space's number, such as `#12`.
    pub number: String,
    /// Whether the title is a rename the daemon has yet to confirm.
    pub renaming: bool,
    pub status: Status,
    /// The agent tool, such as `claude`.
    pub agent: Option<String>,
    pub mode: Option<String>,
    /// The progress line its agent set.
    pub progress: Option<String>,
    pub actions: Vec<Action>,
}

/// The branch and environment toolbar.
#[derive(Debug, Clone)]
pub struct Toolbar {
    pub environment: SpaceKind,
    pub branch: Option<String>,
    /// The workspace whose branch this one builds on.
    pub base: Option<String>,
    /// The worktree's state when it is not ready, such as `preparing`, with
    /// its error.
    pub state: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Composer {
    pub text: String,
    pub placeholder: String,
    /// Sends the text; none while there is nothing to send.
    pub send: Option<Action>,
    /// Why it cannot send yet, such as a missing branch.
    pub hint: Option<String>,
}

/// A new thread's draft, or a start the daemon has yet to answer.
#[derive(Debug, Clone)]
pub struct DraftView {
    pub project: String,
    pub environment: SpaceKind,
    /// Chooses each environment, while the draft can change.
    pub environments: Vec<Action>,
    pub branch: String,
    /// Whether the environment takes a branch.
    pub takes_branch: bool,
    pub composer: Composer,
    /// Whether it waits for the daemon to start it.
    pub starting: bool,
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
        requests: requests::requests(model, space),
        composer: composer(model, space),
        stale: (model.replica.stale(&key)).map(|stale| stale_text(stale, model.now)),
    })
}

fn header(model: &Model, record: &SpaceRecord) -> Header {
    let space = &record.space;
    let terminal = TerminalTarget::Agent {
        space: space.id.clone(),
    };
    let mut actions = vec![Action::new("Open terminal", Msg::OpenTerminal(terminal))];
    if space.worktree.is_some() {
        actions.push(Action::new("Diff", Msg::OpenPanel(PanelTab::Diff)));
    }
    actions.push(Action::new("Pull request", Msg::OpenPanel(PanelTab::Pr)));
    Header {
        title: title(model, record),
        number: format!("#{}", space.number),
        renaming: model.writes.name_of(&space.id).is_some(),
        status: status(record, &model.replica),
        agent: space.agent.as_ref().map(ToString::to_string),
        mode: space.mode.as_ref().map(|mode| mode.as_str().to_owned()),
        progress: (space.progress.as_ref()).and_then(|progress| progress.status.clone()),
        actions,
    }
}

fn toolbar(record: &SpaceRecord) -> Toolbar {
    let worktree = record.space.worktree.as_ref();
    let state = worktree
        .filter(|tree| tree.state != shoal_protocol::state::WorkspaceState::Ready)
        .map(|tree| match &tree.error {
            Some(error) => format!("{}: {error}", tree.state.as_str()),
            None => tree.state.as_str().to_owned(),
        });
    Toolbar {
        environment: SpaceKind::of(worktree.is_some()),
        branch: branch(record),
        base: (worktree.and_then(|tree| tree.base_workspace.as_ref()))
            .map(|base| base.name.to_string()),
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
    let environments = [SpaceKind::Workspace, SpaceKind::Chat]
        .into_iter()
        .map(|kind| Action::new(environment_label(kind), Msg::SetEnvironment(kind)))
        .collect();
    let hint = match draft.environment {
        SpaceKind::Workspace if draft.branch.trim().is_empty() => {
            Some("Name the branch the workspace starts on".to_owned())
        }
        _ => None,
    };
    let send =
        start_of(draft).map(|_| Action::with_role("Start", Msg::SubmitComposer, Role::Primary));
    DraftView {
        project: project_name(model, &draft.repository),
        environment: draft.environment,
        environments,
        branch: draft.branch.clone(),
        takes_branch: draft.environment == SpaceKind::Workspace,
        composer: Composer {
            text: draft.task.clone(),
            placeholder: "What should the agent do?".to_owned(),
            send,
            hint,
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
        environment: start.environment,
        environments: Vec::new(),
        branch: start.branch.clone().unwrap_or_default(),
        takes_branch: start.environment == SpaceKind::Workspace,
        composer: Composer {
            text: start.task.clone(),
            placeholder: String::new(),
            send: None,
            hint: Some("Starting".to_owned()),
        },
        starting: true,
    })
}

fn environment_label(kind: SpaceKind) -> &'static str {
    match kind {
        SpaceKind::Workspace => "Workspace",
        SpaceKind::Chat => "Chat",
    }
}

fn project_name(model: &Model, repository: &shoal_ids::repository_ids::RepositoryId) -> String {
    (model.replica.repositories())
        .find(|candidate| candidate.id == *repository)
        .map(|found| found.display_name().to_owned())
        .unwrap_or_else(|| repository.to_string())
}

#[cfg(test)]
mod tests;
