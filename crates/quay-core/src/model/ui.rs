//! What the user has open, selected and typed, apart from the records.
use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{demos::Running, files::AttachedFile, item_numbers::ItemNumber};

use crate::{
    effects::{LoadId, TerminalTarget},
    messages::{PanelTab, ProjectKey},
    writes::WriteId,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct Ui {
    pub(crate) selection: Selection,
    pub(crate) sidebar_filter: String,
    pub(crate) collapsed: BTreeSet<ProjectKey>,
    /// The unsent text of each space's composer.
    pub(crate) composers: BTreeMap<SpaceId, String>,
    /// The unsent answer to each question.
    pub(crate) answers: BTreeMap<ItemNumber, String>,
    /// The new thread drafted in each repository.
    pub(crate) drafts: BTreeMap<RepositoryId, Draft>,
    pub(crate) panel: Option<PanelTab>,
    pub(crate) loads: Loads,
    pub(crate) drawer: Drawer,
    pub(crate) palette: Option<PaletteState>,
    pub(crate) settings_open: bool,
    pub(crate) notices: Vec<Notice>,
    next_notice: u64,
    /// The repository whose open items the client subscribes to.
    pub(crate) followed_items: Option<RepositoryId>,
    /// Why the subscription to those items was last lost, until it reports
    /// again.
    pub(crate) items_lost: Option<String>,
}

/// What the main view shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Selection {
    #[default]
    None,
    Space(SpaceId),
    /// The new thread the user is writing in a repository.
    Draft(RepositoryId),
    /// A new thread whose start the daemon has yet to answer.
    Starting(WriteId),
    /// The open issues and PRs of a repository.
    Items(RepositoryId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) repository: RepositoryId,
    pub(crate) branch: String,
    pub(crate) task: String,
}

/// What the right panel read of each space.
#[derive(Debug, Clone, Default)]
pub(crate) struct Loads {
    pub(crate) diffs: Loaded<String>,
    pub(crate) files: Loaded<Vec<AttachedFile>>,
    pub(crate) demos: Loaded<Vec<Running>>,
    next: u64,
}

impl Loads {
    /// A read no other read shares.
    pub(crate) fn next_id(&mut self) -> LoadId {
        self.next += 1;
        LoadId::new(self.next)
    }
}

/// What a panel read of each space, or is reading, with the read whose
/// answer it takes.
#[derive(Debug, Clone)]
pub(crate) struct Loaded<T>(BTreeMap<SpaceId, (LoadId, Load<T>)>);

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Load<T> {
    Loading,
    Loaded(T),
    Failed(String),
}

impl<T> Loaded<T> {
    pub(crate) fn start(&mut self, space: SpaceId, id: LoadId) {
        self.0.insert(space, (id, Load::Loading));
    }

    /// Take the answer of the read `id`, unless a later read of the space
    /// started since, whose answer it waits for instead.
    pub(crate) fn finish(&mut self, space: SpaceId, id: LoadId, result: Result<T, String>) {
        let Some((current, load)) = self.0.get_mut(&space) else {
            return;
        };
        if *current == id {
            *load = match result {
                Ok(value) => Load::Loaded(value),
                Err(reason) => Load::Failed(reason),
            };
        }
    }

    pub(crate) fn get(&self, space: &SpaceId) -> Option<&Load<T>> {
        self.0.get(space).map(|(_, load)| load)
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Drawer {
    pub(crate) open: bool,
    pub(crate) active: Option<TerminalTarget>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PaletteState {
    pub(crate) query: String,
    /// The index of the selected item among those the query matches.
    pub(crate) selected: usize,
}

/// Something the user should know that no screen shows, such as why the
/// daemon refused a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) detail: String,
    /// What the user wrote that a refused write could not give back.
    pub(crate) unsent: Option<String>,
}

impl Ui {
    pub(crate) fn selected_space(&self) -> Option<&SpaceId> {
        match &self.selection {
            Selection::Space(space) => Some(space),
            _ => None,
        }
    }

    pub(crate) fn toggle_project(&mut self, project: ProjectKey) {
        if !self.collapsed.remove(&project) {
            self.collapsed.insert(project);
        }
    }

    pub(crate) fn filter_sidebar(&mut self, filter: String) {
        self.sidebar_filter = filter;
    }

    /// Open the draft of a new thread in `repository`, as the user left it.
    pub(crate) fn draft_thread(&mut self, repository: RepositoryId) {
        self.drafts
            .entry(repository.clone())
            .or_insert_with(|| Draft {
                repository: repository.clone(),
                branch: String::new(),
                task: String::new(),
            });
        self.selection = Selection::Draft(repository);
    }

    /// The draft the user is writing.
    pub(crate) fn selected_draft(&mut self) -> Option<&mut Draft> {
        match &self.selection {
            Selection::Draft(repository) => self.drafts.get_mut(repository),
            _ => None,
        }
    }

    pub(crate) fn edit_branch(&mut self, branch: String) {
        if let Some(draft) = self.selected_draft() {
            draft.branch = branch;
        }
    }

    pub(crate) fn edit_composer(&mut self, text: String) {
        match &self.selection {
            Selection::Space(space) => {
                self.composers.insert(space.clone(), text);
            }
            Selection::Draft(_) => {
                if let Some(draft) = self.selected_draft() {
                    draft.task = text;
                }
            }
            Selection::None | Selection::Starting(_) | Selection::Items(_) => {}
        }
    }

    /// Put `text` back into `space`'s composer, before what the user has
    /// typed there since.
    pub(crate) fn restore_composer(&mut self, space: SpaceId, text: String) {
        restore(self.composers.entry(space).or_default(), text);
    }

    /// Put the task and branch of a refused start back into its
    /// repository's draft, keeping what the user has typed there since.
    pub(crate) fn restore_draft(&mut self, refused: Draft) {
        let draft = (self.drafts.entry(refused.repository.clone())).or_insert_with(|| Draft {
            repository: refused.repository.clone(),
            branch: String::new(),
            task: String::new(),
        });
        if draft.branch.trim().is_empty() {
            draft.branch = refused.branch;
        }
        restore(&mut draft.task, refused.task);
    }

    pub(crate) fn edit_answer(&mut self, thread: ItemNumber, text: String) {
        self.answers.insert(thread, text);
    }

    /// Put `text` back as the answer to `thread`, before what the user has
    /// typed there since.
    pub(crate) fn restore_answer(&mut self, thread: ItemNumber, text: String) {
        restore(self.answers.entry(thread).or_default(), text);
    }

    pub(crate) fn close_panel(&mut self) {
        self.panel = None;
    }

    pub(crate) fn open_palette(&mut self) {
        self.palette = Some(PaletteState::default());
    }

    pub(crate) fn filter_palette(&mut self, query: String) {
        if let Some(palette) = &mut self.palette {
            *palette = PaletteState { query, selected: 0 };
        }
    }

    pub(crate) fn close_palette(&mut self) {
        self.palette = None;
    }

    pub(crate) fn open_settings(&mut self) {
        self.settings_open = true;
    }

    pub(crate) fn close_settings(&mut self) {
        self.settings_open = false;
    }

    pub(crate) fn notify(&mut self, title: &str, detail: String, unsent: Option<String>) {
        self.next_notice += 1;
        self.notices.push(Notice {
            id: self.next_notice,
            title: title.to_owned(),
            detail,
            unsent,
        });
    }

    pub(crate) fn dismiss_notice(&mut self, id: u64) {
        self.notices.retain(|notice| notice.id != id);
    }
}

/// Put the refused `text` back into `slot`, ahead of what the user has
/// typed there since, so neither is lost.
fn restore(slot: &mut String, text: String) {
    *slot = match slot.trim() {
        "" => text,
        typed => format!("{text}\n\n{typed}"),
    };
}
