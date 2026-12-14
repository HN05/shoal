use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{alerts::Alert, item_numbers::ItemNumber, space_names::SpaceName};

use super::{Draft, Model, Selection};
use crate::{
    effects::{DaemonEffect, Effect},
    starts::{self, StartChoices, StartOf, TitledItem},
    writes::{Pick, ShownRequest, Start, Write, WriteId},
};

impl Model {
    pub(super) fn select_space(&mut self, space: SpaceId) -> Vec<Effect> {
        self.ui.selection = Selection::Space(space);
        let mut effects = self.load_panel();
        effects.extend(self.show_drawer());
        effects
    }

    pub(super) fn submit_composer(&mut self) -> Vec<Effect> {
        match self.ui.selection.clone() {
            Selection::Space(space) => self.send_message(space),
            Selection::Draft(repository) => self.start_thread(repository),
            Selection::None | Selection::Starting(_) | Selection::Items(_) => Vec::new(),
        }
    }

    fn send_message(&mut self, space: SpaceId) -> Vec<Effect> {
        let text = self.ui.composers.remove(&space).unwrap_or_default();
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let write = Write::Message {
            space,
            text: text.to_owned(),
        };
        self.issue(write).1
    }

    /// Mark as read those of `alerts` that no mark on its way covers.
    pub(super) fn read_alerts(&mut self, mut alerts: Vec<Alert>) -> Vec<Effect> {
        alerts.retain(|alert| !self.writes.reads(alert));
        if alerts.is_empty() {
            return Vec::new();
        }
        self.issue(Write::ReadAlerts(alerts)).1
    }

    /// Draft a thread in `repository`, and read what the daemon offers it
    /// to start with now, since the config may have changed since the last
    /// draft. A read on its way answers for this draft too.
    pub(super) fn draft_thread(&mut self, repository: RepositoryId) -> Vec<Effect> {
        let of = self.ui.draft_thread(repository).of();
        self.read_start_choices(of)
    }

    /// Draft a thread in `repository` that starts on `item`, in place of
    /// the item the repository's draft started on before.
    pub(super) fn draft_thread_on(
        &mut self,
        repository: RepositoryId,
        item: TitledItem,
    ) -> Vec<Effect> {
        let draft = self.ui.draft_thread(repository);
        draft.item = Some(item);
        let of = draft.of();
        self.read_start_choices(of)
    }

    /// Start the draft that shows on its repository alone.
    pub(super) fn detach_item(&mut self) -> Vec<Effect> {
        let Some(draft) = self.ui.selected_draft() else {
            return Vec::new();
        };
        draft.item = None;
        let of = draft.of();
        self.read_start_choices(of)
    }

    fn read_start_choices(&mut self, of: StartOf) -> Vec<Effect> {
        if !self.ui.loads.starts.begin(of.clone()) {
            return Vec::new();
        }
        vec![Effect::Daemon(DaemonEffect::ReadStartChoices { of })]
    }

    fn start_thread(&mut self, repository: RepositoryId) -> Vec<Effect> {
        let draft = self.ui.drafts.get(&repository);
        let choices = draft.and_then(|draft| self.ui.loads.starts.get(&draft.of()));
        let Some(start) = draft.and_then(|draft| start_of(draft, choices)) else {
            return Vec::new();
        };
        self.ui.drafts.remove(&repository);
        let (id, effects) = self.issue(Write::Start(start));
        self.ui.selection = Selection::Starting(id);
        effects
    }

    pub(super) fn submit_answer(&mut self, thread: ItemNumber) -> Vec<Effect> {
        let text = self.ui.answers.remove(&thread).unwrap_or_default();
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let write = Write::Answer {
            thread,
            text: text.to_owned(),
        };
        self.issue(write).1
    }

    /// A thread takes one pick at a time: its surface is answered once.
    pub(super) fn pick(&mut self, pick: Pick) -> Vec<Effect> {
        if self.writes.pick_in(pick.thread).is_some() {
            return Vec::new();
        }
        self.issue(Write::Pick(pick)).1
    }

    pub(super) fn decide(&mut self, shown: ShownRequest, approve: bool) -> Vec<Effect> {
        if self.writes.decision_on(shown.request()).is_some() {
            return Vec::new();
        }
        self.issue(Write::Decide { shown, approve }).1
    }

    /// Send `control`, an interrupt or a resume of the agent of `space`,
    /// which takes one at a time.
    pub(super) fn control_agent(&mut self, space: &SpaceId, control: Write) -> Vec<Effect> {
        if self.writes.controls_agent_of(space) {
            return Vec::new();
        }
        self.issue(control).1
    }

    pub(super) fn rename(&mut self, space: SpaceId, name: String) -> Vec<Effect> {
        match SpaceName::parse(&name) {
            Ok(name) => self.issue(Write::Rename { space, name }).1,
            Err(error) => {
                self.ui.notify("Rename refused", format!("{error:#}"), None);
                Vec::new()
            }
        }
    }

    pub(super) fn issue(&mut self, write: Write) -> (WriteId, Vec<Effect>) {
        let id = self.writes.issue(write.clone(), &self.replica, self.now);
        (id, vec![Effect::Daemon(DaemonEffect::Write { id, write })])
    }
}

/// The start `draft` asks for once it has a task or an item to start on,
/// in the mode and with the agent that `choices` settles for it. It names a
/// branch only where its mode starts a workspace and no item names one.
pub(crate) fn start_of(draft: &Draft, choices: Option<&StartChoices>) -> Option<Start> {
    let task = draft.task.trim();
    let mode = choices.and_then(|choices| choices.mode(draft.mode.as_ref()));
    let agent = choices.and_then(|choices| choices.agent(draft.agent.as_ref()));
    let branch = draft.branch.trim();
    let branch = (!branch.is_empty()).then(|| branch.to_owned());
    let (branch, unsent_branch) = match takes_branch(draft, choices) {
        true => (branch, None),
        false => (None, branch),
    };
    (!task.is_empty() || draft.item.is_some()).then(|| Start {
        repository: draft.repository.clone(),
        branch,
        unsent_branch,
        task: task.to_owned(),
        mode: mode.map(|mode| mode.name.clone()),
        agent: agent.cloned(),
        item: draft.item.clone(),
    })
}

/// Whether the start of `draft` names a branch: its mode opens a workspace
/// on one, and it starts on no item, which names the branch itself.
pub(crate) fn takes_branch(draft: &Draft, choices: Option<&StartChoices>) -> bool {
    let mode = choices.and_then(|choices| choices.mode(draft.mode.as_ref()));
    draft.item.is_none() && starts::takes_branch(mode)
}
