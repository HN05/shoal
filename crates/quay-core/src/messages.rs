use std::path::PathBuf;

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent::Agent,
    alerts::Alert,
    config::modes::ModeName,
    demos::Running,
    files::AttachedFile,
    item_numbers::ItemNumber,
    subscriptions::Update,
    time::UnixTime,
    transcripts::{
        FollowedSession,
        events::{SessionEvents, SessionPage},
    },
};

use crate::{
    effects::{LoadId, TerminalTarget},
    removals::Removal,
    replica::Source,
    settings::{Change, Settings},
    starts::StartChoices,
    writes::{Accepted, Pick, ShownRequest, WriteId},
};

#[derive(Debug, Clone)]
pub enum Msg {
    Records {
        source: Source,
        update: Update,
        at: UnixTime,
    },
    SourceLost {
        source: Source,
        reason: String,
    },
    Tick(UnixTime),
    WriteAccepted {
        id: WriteId,
        accepted: Accepted,
    },
    WriteRefused {
        id: WriteId,
        reason: String,
    },
    SessionPageRead {
        space: SpaceId,
        file: PathBuf,
        result: Result<Box<SessionPage>, String>,
    },
    DiffLoaded {
        space: SpaceId,
        load: LoadId,
        result: Result<String, String>,
    },
    FilesLoaded {
        space: SpaceId,
        load: LoadId,
        result: Result<Vec<AttachedFile>, String>,
    },
    DemosLoaded {
        space: SpaceId,
        load: LoadId,
        result: Result<Vec<Running>, String>,
    },
    DemoForwarded {
        space: SpaceId,
        name: String,
        result: Result<String, String>,
    },
    SessionFollowed {
        space: SpaceId,
        session: Box<FollowedSession>,
    },
    SessionEvents {
        space: SpaceId,
        events: SessionEvents,
    },
    SessionLost {
        space: SpaceId,
        reason: String,
    },
    SettingsLoaded(Settings),
    StartChoicesRead {
        repository: RepositoryId,
        choices: StartChoices,
    },
    /// The daemon could not say what a new thread of `repository` may
    /// start with.
    StartChoicesLost {
        repository: RepositoryId,
    },
    RemovalChecked {
        space: SpaceId,
        result: Result<Box<Removal>, String>,
    },

    SelectSpace(SpaceId),
    ReadEarlierSession(SpaceId),
    ToggleProject(ProjectKey),
    FilterSidebar(String),
    NewThread(RepositoryId),
    ShowItems(RepositoryId),
    EditBranch(String),
    ChooseMode(ModeName),
    ChooseAgent(Agent),
    EditComposer(String),
    SubmitComposer,
    EditAnswer {
        thread: ItemNumber,
        text: String,
    },
    SubmitAnswer(ItemNumber),
    Pick(Pick),
    Decide {
        request: ShownRequest,
        approve: bool,
    },
    ReadAlerts(Vec<Alert>),
    Interrupt(SpaceId),
    Resume(SpaceId),
    /// Ask the daemon what removing the space takes, to confirm it.
    RemoveSpace(SpaceId),
    ConfirmRemoval,
    CancelRemoval,
    Rename {
        space: SpaceId,
        name: String,
    },
    OpenPanel(PanelTab),
    ClosePanel,
    ReloadPanel,
    ToggleDrawer,
    OpenTerminal(TerminalTarget),
    OpenPalette,
    FilterPalette(String),
    MovePalette(isize),
    RunPalette,
    ClosePalette,
    OpenSettings,
    CloseSettings,
    ChangeSetting(Change),
    OpenUrl(String),
    OpenDemo {
        space: SpaceId,
        name: String,
    },
    DismissNotice(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectKey {
    Repository(RepositoryId),
    NoRepository,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelTab {
    Diff,
    Files,
    Preview,
    Pr,
}

impl PanelTab {
    pub const ALL: [Self; 4] = [Self::Diff, Self::Files, Self::Preview, Self::Pr];

    pub fn label(self) -> &'static str {
        match self {
            Self::Diff => "Diff",
            Self::Files => "Files",
            Self::Preview => "Preview",
            Self::Pr => "PR",
        }
    }
}
