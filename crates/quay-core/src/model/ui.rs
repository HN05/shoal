use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent::Agent, config::modes::ModeName, demos::Running, files::AttachedFile,
    item_numbers::ItemNumber,
};

use crate::{
    effects::{LoadId, TerminalTarget},
    messages::{PanelTab, ProjectKey},
    removals::Removal,
    starts::{StartChoices, StartOf, TitledItem},
    views::Kept,
    writes::WriteId,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct Ui {
    pub(crate) selection: Selection,
    pub(crate) sidebar_filter: String,
    pub(crate) collapsed: BTreeSet<ProjectKey>,
    pub(crate) composers: BTreeMap<SpaceId, String>,
    pub(crate) answers: BTreeMap<ItemNumber, String>,
    pub(crate) drafts: BTreeMap<RepositoryId, Draft>,
    pub(crate) panel: Option<PanelTab>,
    pub(crate) loads: Loads,
    pub(crate) drawer: Drawer,
    pub(crate) palette: Option<PaletteState>,
    pub(crate) settings_open: bool,
    pub(crate) removal: Option<Removing>,
    pub(crate) notices: Vec<Notice>,
    next_notice: u64,
    pub(crate) followed_items: Option<RepositoryId>,
    pub(crate) items_lost: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Selection {
    #[default]
    None,
    Space(SpaceId),
    Draft(RepositoryId),
    Starting(WriteId),
    Items(RepositoryId),
}

/// The removal the user is asked to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Removing {
    /// The daemon has yet to say what removing the space takes.
    Checking(SpaceId),
    Confirming(Removal),
}

impl Removing {
    pub(crate) fn space(&self) -> &SpaceId {
        match self {
            Self::Checking(space) => space,
            Self::Confirming(removal) => &removal.space,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) repository: RepositoryId,
    pub(crate) branch: String,
    pub(crate) task: String,
    pub(crate) mode: Option<ModeName>,
    pub(crate) agent: Option<Agent>,
    /// The open issue or PR the thread starts on.
    pub(crate) item: Option<TitledItem>,
}

impl Draft {
    /// What the thread starts on, which the daemon's choices are read for.
    pub(crate) fn of(&self) -> StartOf {
        StartOf {
            repository: self.repository.clone(),
            item: self.item.as_ref().map(|titled| titled.item),
        }
    }

    fn new(repository: RepositoryId) -> Self {
        Self {
            repository,
            branch: String::new(),
            task: String::new(),
            mode: None,
            agent: None,
            item: None,
        }
    }

    /// Whether the user has said nothing of what its thread starts on.
    fn is_blank(&self) -> bool {
        self.item.is_none() && self.task.trim().is_empty() && self.branch.trim().is_empty()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Loads {
    pub(crate) diffs: Loaded<String>,
    pub(crate) files: Loaded<Vec<AttachedFile>>,
    pub(crate) demos: Loaded<Vec<Running>>,
    pub(crate) starts: StartsRead,
    next: u64,
}

impl Loads {
    pub(crate) fn next_id(&mut self) -> LoadId {
        self.next += 1;
        LoadId::new(self.next)
    }
}

/// What new threads may start with, for each thing one starts on, read by
/// one read at a time, so no answer arrives after a later read's.
#[derive(Debug, Clone, Default)]
pub(crate) struct StartsRead {
    choices: BTreeMap<StartOf, StartChoices>,
    reading: BTreeSet<StartOf>,
}

impl StartsRead {
    /// Whether a read for `of` is to start: none is on its way.
    pub(crate) fn begin(&mut self, of: StartOf) -> bool {
        self.reading.insert(of)
    }

    pub(crate) fn finish(&mut self, of: StartOf, read: Option<StartChoices>) {
        self.reading.remove(&of);
        match read {
            Some(choices) => self.choices.insert(of, choices),
            None => self.choices.remove(&of),
        };
    }

    pub(crate) fn get(&self, of: &StartOf) -> Option<&StartChoices> {
        self.choices.get(of)
    }
}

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
    pub(crate) selected: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) kept: Option<Kept>,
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

    /// Show the draft of a thread in `repository`, a new one unless one
    /// waits there.
    pub(crate) fn draft_thread(&mut self, repository: RepositoryId) -> &mut Draft {
        self.selection = Selection::Draft(repository.clone());
        (self.drafts.entry(repository.clone())).or_insert_with(|| Draft::new(repository))
    }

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

    pub(crate) fn choose_mode(&mut self, mode: ModeName) {
        if let Some(draft) = self.selected_draft() {
            draft.mode = Some(mode);
        }
    }

    pub(crate) fn choose_agent(&mut self, agent: Agent) {
        if let Some(draft) = self.selected_draft() {
            draft.agent = Some(agent);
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

    pub(crate) fn restore_composer(&mut self, space: SpaceId, text: String) {
        restore(self.composers.entry(space).or_default(), text);
    }

    /// Returns a refused start to its repository's draft. A draft the user
    /// has since begun on something else stays as it is, and `refused`
    /// comes back.
    pub(crate) fn restore_draft(&mut self, refused: Draft) -> Option<Draft> {
        let draft = (self.drafts.entry(refused.repository.clone()))
            .or_insert_with(|| Draft::new(refused.repository.clone()));
        if draft.of() != refused.of() && !draft.is_blank() {
            return Some(refused);
        }
        if draft.branch.trim().is_empty() {
            draft.branch = refused.branch;
        }
        draft.mode = draft.mode.take().or(refused.mode);
        draft.agent = draft.agent.take().or(refused.agent);
        draft.item = draft.item.take().or(refused.item);
        restore(&mut draft.task, refused.task);
        None
    }

    pub(crate) fn edit_answer(&mut self, thread: ItemNumber, text: String) {
        self.answers.insert(thread, text);
    }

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

    pub(crate) fn notify(&mut self, title: &str, detail: String, kept: Option<Kept>) {
        self.next_notice += 1;
        self.notices.push(Notice {
            id: self.next_notice,
            title: title.to_owned(),
            detail,
            kept,
        });
    }

    pub(crate) fn dismiss_notice(&mut self, id: u64) {
        self.notices.retain(|notice| notice.id != id);
    }
}

fn restore(slot: &mut String, text: String) {
    *slot = match slot.trim() {
        "" => text,
        typed => format!("{text}\n\n{typed}"),
    };
}
