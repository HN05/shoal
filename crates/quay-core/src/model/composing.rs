//! What the user writes to Shoal: messages, answers, decisions, renames and
//! new threads, each sent as a pending write.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{item_numbers::ItemNumber, model::SpaceKind, space_names::SpaceName};

use super::{Draft, Model, Selection};
use crate::{
    effects::{DaemonEffect, Effect},
    writes::{Start, Write, WriteId},
};

impl Model {
    pub(super) fn select_space(&mut self, space: SpaceId) -> Vec<Effect> {
        self.ui.selection = Selection::Space(space);
        self.load_panel()
    }

    pub(super) fn submit_composer(&mut self) -> Vec<Effect> {
        match self.ui.selection.clone() {
            Selection::Space(space) => self.send_message(space),
            Selection::Draft(draft) => self.start_thread(draft),
            Selection::None | Selection::Starting(_) => Vec::new(),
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

    fn start_thread(&mut self, draft: Draft) -> Vec<Effect> {
        let Some(start) = start_of(&draft) else {
            return Vec::new();
        };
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

    pub(super) fn decide(&mut self, approval: ItemNumber, approve: bool) -> Vec<Effect> {
        if self.writes.decision_on(approval).is_some() {
            return Vec::new();
        }
        self.issue(Write::Decide { approval, approve }).1
    }

    pub(super) fn rename(&mut self, space: SpaceId, name: String) -> Vec<Effect> {
        match SpaceName::parse(&name) {
            Ok(name) => self.issue(Write::Rename { space, name }).1,
            Err(error) => {
                self.ui.notify("Rename refused", format!("{error:#}"));
                Vec::new()
            }
        }
    }

    /// Show `write` as pending and ask the runtime to send it.
    fn issue(&mut self, write: Write) -> (WriteId, Vec<Effect>) {
        let id = self.writes.issue(write.clone(), &self.replica, self.now);
        (id, vec![Effect::Daemon(DaemonEffect::Write { id, write })])
    }
}

/// The start `draft` asks for, once it has a task, and a branch for a
/// workspace.
pub(crate) fn start_of(draft: &Draft) -> Option<Start> {
    let task = draft.task.trim();
    let branch = draft.branch.trim();
    let branch = match draft.environment {
        SpaceKind::Workspace if branch.is_empty() => return None,
        SpaceKind::Workspace => Some(branch.to_owned()),
        SpaceKind::Chat => None,
    };
    (!task.is_empty()).then(|| Start {
        repository: draft.repository.clone(),
        environment: draft.environment,
        branch,
        task: task.to_owned(),
    })
}
