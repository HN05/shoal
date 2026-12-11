use std::path::PathBuf;

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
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
    replica::Source,
    settings::{Change, Settings},
    writes::{Accepted, ShownRequest, WriteId},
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
    /// The page of `file` before the records the client holds of
    /// `space`'s session was read, or why it was not.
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
    /// The follow of `space`'s session reports `session`'s events from now
    /// on: at its start, and when the space goes on in another session.
    SessionFollowed {
        space: SpaceId,
        session: Box<FollowedSession>,
    },
    /// Events of a file of the session `space`'s follow reports.
    SessionEvents {
        space: SpaceId,
        events: SessionEvents,
    },
    /// The follow of `space`'s session was lost, for `reason`.
    SessionLost {
        space: SpaceId,
        reason: String,
    },
    SettingsLoaded(Settings),

    SelectSpace(SpaceId),
    /// Read the page before what the client holds of each file of
    /// `space`'s followed session.
    ReadEarlierSession(SpaceId),
    ToggleProject(ProjectKey),
    FilterSidebar(String),
    NewThread(RepositoryId),
    ShowItems(RepositoryId),
    EditBranch(String),
    EditComposer(String),
    SubmitComposer,
    EditAnswer {
        thread: ItemNumber,
        text: String,
    },
    SubmitAnswer(ItemNumber),
    Decide {
        request: ShownRequest,
        approve: bool,
    },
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
