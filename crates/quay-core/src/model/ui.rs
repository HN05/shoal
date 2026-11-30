//! What the user has open, selected and typed, apart from the records.
use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{item_numbers::ItemNumber, model::SpaceKind};

use crate::{messages::ProjectKey, writes::WriteId};

#[derive(Debug, Clone, Default)]
pub(crate) struct Ui {
    pub(crate) selection: Selection,
    pub(crate) sidebar_filter: String,
    pub(crate) collapsed: BTreeSet<ProjectKey>,
    /// The unsent text of each space's composer.
    pub(crate) composers: BTreeMap<SpaceId, String>,
    /// The unsent answer to each question.
    pub(crate) answers: BTreeMap<ItemNumber, String>,
    pub(crate) notices: Vec<Notice>,
    next_notice: u64,
}

/// What the main view shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Selection {
    #[default]
    None,
    Space(SpaceId),
    /// A new thread the user is writing.
    Draft(Draft),
    /// A new thread whose start the daemon has yet to answer.
    Starting(WriteId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) repository: RepositoryId,
    pub(crate) environment: SpaceKind,
    pub(crate) branch: String,
    pub(crate) task: String,
}

/// Something the user should know that no screen shows, such as why the
/// daemon refused a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) detail: String,
}

impl Ui {
    pub(crate) fn toggle_project(&mut self, project: ProjectKey) {
        if !self.collapsed.remove(&project) {
            self.collapsed.insert(project);
        }
    }

    pub(crate) fn filter_sidebar(&mut self, filter: String) {
        self.sidebar_filter = filter;
    }

    pub(crate) fn draft_thread(&mut self, repository: RepositoryId) {
        self.selection = Selection::Draft(Draft {
            repository,
            environment: SpaceKind::Workspace,
            branch: String::new(),
            task: String::new(),
        });
    }

    pub(crate) fn set_environment(&mut self, environment: SpaceKind) {
        if let Selection::Draft(draft) = &mut self.selection {
            draft.environment = environment;
        }
    }

    pub(crate) fn edit_branch(&mut self, branch: String) {
        if let Selection::Draft(draft) = &mut self.selection {
            draft.branch = branch;
        }
    }

    pub(crate) fn edit_composer(&mut self, text: String) {
        match &mut self.selection {
            Selection::Space(space) => {
                self.composers.insert(space.clone(), text);
            }
            Selection::Draft(draft) => draft.task = text,
            Selection::None | Selection::Starting(_) => {}
        }
    }

    /// Put `text` back into `space`'s composer, unless the user has since
    /// typed something else there.
    pub(crate) fn restore_composer(&mut self, space: SpaceId, text: String) {
        let composer = self.composers.entry(space).or_default();
        if composer.trim().is_empty() {
            *composer = text;
        }
    }

    pub(crate) fn edit_answer(&mut self, thread: ItemNumber, text: String) {
        self.answers.insert(thread, text);
    }

    /// Put `text` back as the answer to `thread`, unless the user has since
    /// typed another.
    pub(crate) fn restore_answer(&mut self, thread: ItemNumber, text: String) {
        let answer = self.answers.entry(thread).or_default();
        if answer.trim().is_empty() {
            *answer = text;
        }
    }

    pub(crate) fn notify(&mut self, title: impl Into<String>, detail: impl Into<String>) {
        self.next_notice += 1;
        self.notices.push(Notice {
            id: self.next_notice,
            title: title.into(),
            detail: detail.into(),
        });
    }

    pub(crate) fn dismiss_notice(&mut self, id: u64) {
        self.notices.retain(|notice| notice.id != id);
    }
}
