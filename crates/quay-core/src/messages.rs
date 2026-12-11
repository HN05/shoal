//! What changes the model: results a runtime or the shell reports, and what
//! the user does.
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
    /// A source reported `update` at `at`.
    Records {
        source: Source,
        update: Update,
        at: UnixTime,
    },
    /// The connection to `source` was lost, for `reason`.
    SourceLost {
        source: Source,
        reason: String,
    },
    /// The time is now `at`, which relative times are read against.
    Tick(UnixTime),
    WriteAccepted {
        id: WriteId,
        accepted: Accepted,
    },
    /// The daemon refused the write `id`, for `reason`.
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
    /// The forward of `space`'s demo `name` serves at the location given,
    /// or failed or stopped for the reason given.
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
    /// The settings the shell stored.
    SettingsLoaded(Settings),

    SelectSpace(SpaceId),
    /// Read the page before what the client holds of each file of
    /// `space`'s followed session.
    ReadEarlierSession(SpaceId),
    ToggleProject(ProjectKey),
    FilterSidebar(String),
    /// Draft a new thread in a repository.
    NewThread(RepositoryId),
    /// Show a repository's open issues and PRs.
    ShowItems(RepositoryId),
    /// Set the branch a drafted thread's worktree starts on; none starts
    /// it without a worktree.
    EditBranch(String),
    EditComposer(String),
    /// Send the composer's text: a message to the selected space's agent,
    /// or the drafted thread's task.
    SubmitComposer,
    EditAnswer {
        thread: ItemNumber,
        text: String,
    },
    SubmitAnswer(ItemNumber),
    /// Approve or deny the request as the user was shown it.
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
    /// Read what the open panel shows again.
    ReloadPanel,
    ToggleDrawer,
    OpenTerminal(TerminalTarget),
    OpenPalette,
    FilterPalette(String),
    /// Move the palette's selection down by `by` items, or up when negative.
    MovePalette(isize),
    /// Run the palette's selected item.
    RunPalette,
    ClosePalette,
    OpenSettings,
    CloseSettings,
    ChangeSetting(Change),
    OpenUrl(String),
    /// Open `space`'s demo `name`, which another machine runs, through a
    /// forward to this machine.
    OpenDemo {
        space: SpaceId,
        name: String,
    },
    DismissNotice(u64),
}

/// A project of the sidebar: a repository, or the spaces of none, such as a
/// master session.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectKey {
    Repository(RepositoryId),
    NoRepository,
}

/// A tab of the right panel.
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
