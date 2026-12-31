use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};
use crate::{
    priority::Priority,
    space_names::{SpaceName, SpaceSelector},
};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceChange {
    #[serde(default, skip_serializing_if = "crate::labels::Change::is_empty")]
    pub labels: crate::labels::Change,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_blocker: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_blocker: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "crate::agent_tiers::AgentSettingsChange::is_empty"
    )]
    pub agent_settings: crate::agent_tiers::AgentSettingsChange,
}

impl SpaceChange {
    pub fn name(name: SpaceName) -> Self {
        Self {
            name: Some(name),
            ..Self::default()
        }
    }

    pub fn priority(priority: Priority) -> Self {
        Self {
            priority: Some(priority),
            ..Self::default()
        }
    }

    pub fn edits_blockers(&self) -> bool {
        !self.add_blocker.is_empty() || !self.remove_blocker.is_empty()
    }

    pub fn checked(&self) -> anyhow::Result<Self> {
        self.labels.check(crate::labels::Owner::Space)?;
        if let Some(reason) = &self.reason {
            anyhow::ensure!(!self.add_blocker.is_empty(), "--reason needs --add-blocker");
            crate::progress::validate_line("blocker reasons", reason)?;
        }
        anyhow::ensure!(
            self.name.is_some()
                || self.priority.is_some()
                || self.edits_blockers()
                || !self.labels.is_empty()
                || !self.agent_settings.is_empty(),
            "no space change requested"
        );
        self.agent_settings.validate()?;
        Ok(Self {
            name: self.name.as_ref().map(SpaceName::checked).transpose()?,
            ..self.clone()
        })
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceMethod {
    ListSpaces {
        question: crate::reach::Question,
    },
    /// How `acting`, the request a picker offers spaces for, judges each
    /// space of this machine the caller sees, in pages.
    JudgeSpaces {
        acting: Box<super::Operation>,
    },
    /// The spaces on every machine for which the caller answers yes to
    /// `question`, in pages: this machine's unless `here` is false, then the
    /// other machines' as the hub lists them, each marked where the caller
    /// controls it. With `acting`, the request a picker offers them for,
    /// each space comes with how that request judges it.
    ListSpacesEverywhere {
        here: bool,
        question: crate::reach::Question,
        /// Whether this machine's spaces include the built-in spaces, where
        /// the caller's scope reaches space 0. Lists show them only with the
        /// other hidden spaces.
        #[serde(default, skip_serializing_if = "crate::model::HiddenSpaces::is_left")]
        hidden: crate::model::HiddenSpaces,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        acting: Option<Box<super::Operation>>,
    },
    FindSpaces {
        target: crate::model::SpaceTarget,
    },
    LocateSpace {
        space: SpaceSelector,
    },
    /// The entity `selector` names that the caller reads, where an item
    /// without its owner takes the one of the space `space`: its
    /// repository, or its own threads and approval requests.
    Resolve {
        selector: shoal_selectors::Selector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
    },
    ContainingWorktree {
        directory: std::path::PathBuf,
        selected: Option<SpaceSelector>,
    },
    /// The worktree `worktree` names, else the innermost that contains
    /// `directory`, which the caller reads. Answers with
    /// [`super::Body::Worktree`].
    FindWorktree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<crate::model::WorktreeSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
    },
    /// Who sets up the worktree `worktree` names, which the caller reads.
    /// The machine that has the worktree answers: this one, or the one the
    /// request's `listing_on` names, for its own worktree or its replica of
    /// one, else the worktree's home. Answers with
    /// [`super::Body::WorktreeSetup`].
    WorktreeSetup {
        worktree: crate::model::WorktreeSelector,
    },
    /// Refuses unless this machine, the home of the worktree `worktree`
    /// names, lets the caller start a space with `access` to it: one that
    /// writes works there. Answers with [`super::Body::Ok`].
    CheckWorktreeAccess {
        worktree: crate::model::WorktreeSelector,
        access: crate::model::Access,
    },
    /// The entity `current` names for the caller, whose working directory
    /// is `directory`: `.` or the current entity of one kind, which the
    /// caller reads.
    ResolveCurrent {
        current: shoal_selectors::Current,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
    },
    /// The page `page` of the entities `selectors` name together, sets
    /// included, that the caller reads, in the context of the space
    /// `space` as for `resolve`.
    ResolveSet {
        selectors: Vec<shoal_selectors::Query>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default)]
        page: crate::entities::Page,
    },
    /// The status line of each entity on the page `page` of those
    /// `selectors` name, as for `resolve_set`.
    StatusLines {
        selectors: Vec<shoal_selectors::Query>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default)]
        page: crate::entities::Page,
    },
    /// The entities of `kinds` that complete a selector after `owner`, or
    /// without one in the context of the space `space`, as for `resolve`,
    /// from what the daemon holds without asking the forge or the hub. An
    /// issue, PR or CI run without its owner is in the registered
    /// repository `repository` names, else the space's. Answers with
    /// [`super::Body::SelectorCandidates`].
    SelectorCandidates {
        kinds: Vec<shoal_selectors::Kind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<shoal_selectors::Selector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
    },
    /// The spaces `spaces` name, or with `machines` every space of those
    /// machines, with those below each when `below`. Each comes once, after
    /// the space above it, with where it runs.
    SelectSpaces {
        spaces: Vec<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        machines: Vec<crate::hub::MachineSelector>,
        below: bool,
    },
    /// Give `space` `access` to `worktree`, held as `hold` says, or change
    /// the access it has, answered with [`super::Body::GivenAccess`].
    SetWorktreeAccess {
        space: SpaceSelector,
        worktree: crate::model::WorktreeSelector,
        access: crate::model::Access,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold: Option<crate::model::WorktreeHold>,
    },
    /// End `space`'s access to `worktree` and its hold, answered with
    /// [`super::Body::ReleasedWorktree`].
    ReleaseWorktree {
        space: SpaceSelector,
        worktree: crate::model::WorktreeSelector,
    },
    /// This machine's worktrees with the spaces that have access to them,
    /// answered with [`super::Body::Worktrees`].
    ListWorktrees,
    /// Send the machine `to` what it makes the replica `asked` from, unless
    /// `held`, its replicas of this machine's worktrees, has one. Answered
    /// with [`super::Body::SentReplica`].
    SendReplica {
        asked: crate::model::AskedReplica,
        to: shoal_ids::member_ids::MemberId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        held: Vec<shoal_ids::worktree_ids::WorktreeId>,
    },
    /// Order the changes of round `round` of the replica of `worktree` on
    /// the machine `from`, this machine's worktree. The request comes as a
    /// delivered file, and the answer goes back to `from` as one with
    /// [`Self::TakeSyncAnswer`] before this is answered.
    SyncWorktree {
        worktree: shoal_ids::worktree_ids::WorktreeId,
        from: shoal_ids::member_ids::MemberId,
        round: u64,
    },
    /// The home's answer to round `round` of this machine's replica of
    /// `worktree`, as a delivered file.
    TakeSyncAnswer {
        worktree: shoal_ids::worktree_ids::WorktreeId,
        round: u64,
    },
    /// The home of the replica `worktree` on this machine has changes the
    /// replica lacks.
    WorktreeChanged {
        worktree: shoal_ids::worktree_ids::WorktreeId,
    },
    /// Answered with [`super::Body::SyncAcked`] once this machine's copy of
    /// `worktree` took its home's changes up to `seq`.
    AwaitSynced {
        worktree: shoal_ids::worktree_ids::WorktreeId,
        seq: crate::file_sync::Version,
    },
    /// Move the caller's space into `to` once the turn of its agent, the
    /// caller, ends, or tell another caller the path of `to`, answered with
    /// [`super::Body::DirectoryChange`].
    ChangeDirectory {
        to: crate::model::DirectoryTarget,
    },
    /// Have the directory of `worktree` on this machine, as a replica when
    /// its home is another machine, answered with
    /// [`super::Body::EnteredWorktree`].
    EnterWorktree {
        worktree: crate::model::WorktreeSelector,
    },
    SetSpace {
        space: SpaceSelector,
        change: SpaceChange,
    },
    /// Move `space`, with the spaces below it, below `parent`, or to the
    /// top level for space 0, answered with [`super::Body::Reparented`].
    ReparentSpace {
        space: SpaceSelector,
        parent: SpaceSelector,
    },
    /// Issue a new scope token that acts for the space `space` until it is
    /// revoked or the space is removed.
    IssueScope {
        space: SpaceSelector,
    },
    RevokeScope {
        space: SpaceSelector,
        token: crate::scope_tokens::ScopeToken,
    },
    /// The variables a process of the space `space` runs with, without a
    /// scope token.
    SpaceEnvironment {
        space: SpaceSelector,
    },
    SpaceStatus {
        space: SpaceSelector,
    },
    /// `space` once the directory its agent works in is found on this
    /// machine, for a shell or an app to enter.
    EnterSpace {
        space: SpaceSelector,
    },
    SpaceSessions {
        space: SpaceSelector,
    },
    /// Follow `session` of an agent of the space, else its agent's current
    /// one, until the client hangs up. It sends the session, then the bytes
    /// of its files as its tool writes them, each from where `start` says.
    FollowSession {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<shoal_ids::agent_session_ids::AgentSessionId>,
        #[serde(flatten)]
        start: crate::transcripts::FollowStart,
        /// The client follows again on its own, as after a daemon restart,
        /// which is no interaction with the agent.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        again: bool,
    },
    /// Follow the events of `session` of an agent of the space, else of its
    /// agent's current one, until the client hangs up. It sends the
    /// session, then the events of each of its files from where `start`
    /// says, then those of the records its tool appends, as
    /// [`super::Body::SessionEvents`].
    FollowSessionEvents {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<shoal_ids::agent_session_ids::AgentSessionId>,
        #[serde(flatten)]
        start: crate::transcripts::events::EventsStart,
        /// The client follows again on its own, as after a daemon restart.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        again: bool,
    },
    /// The events of `page` of `file`, a file of `session` of an agent of
    /// the space, answered with [`super::Body::SessionPage`]. Refused once
    /// the file is no longer the one `identity` names.
    ReadSessionPage {
        space: SpaceSelector,
        session: shoal_ids::agent_session_ids::AgentSessionId,
        file: std::path::PathBuf,
        identity: crate::transcripts::events::FileIdentity,
        #[schemars(with = "u64")]
        page: agent_sessions::Page,
    },
    /// A body an event of `session` names: the bytes of `file` in `range`,
    /// or all of them without one, answered with
    /// [`super::Body::FileBytes`] frames as the daemon reads them, the last
    /// [`crate::files::FileBytes::End`]. With `identity`, refused once the
    /// file is no longer the one it names.
    ReadSessionBody {
        space: SpaceSelector,
        session: shoal_ids::agent_session_ids::AgentSessionId,
        file: std::path::PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<crate::transcripts::events::FileIdentity>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<std::ops::Range<u64>>,
    },
    /// Up to `length` bytes of `file`, a file of `session` of an agent of
    /// the space, from `offset`, answered with
    /// [`super::Body::SessionBytes`].
    ReadSessionFile {
        space: SpaceSelector,
        session: shoal_ids::agent_session_ids::AgentSessionId,
        file: std::path::PathBuf,
        offset: u64,
        length: u64,
    },
    /// Attach the terminal `viewer` describes to an agent's session of the
    /// space, as `shoal attach` does on the space's machine. Answered with
    /// [`super::Body::Ok`], after which the connection carries
    /// [`crate::attaching`] frames both ways until the attach ends. Refused
    /// for a space's process.
    AttachSession {
        space: SpaceSelector,
        #[serde(default)]
        viewer: crate::attaching::Viewer,
    },
    WatchSpaceEvents {
        #[serde(rename = "since")]
        after: Option<crate::events::EventCursor>,
        follow: bool,
    },
    /// The newest `limit` events of a space's log, or Shoal's without
    /// `space`, that `filter` shows, oldest first, in pages.
    SpaceLog {
        space: Option<SpaceSelector>,
        filter: crate::log::LogFilter,
        limit: u32,
    },
}

impl SpaceMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListSpaces { .. }
            | Self::JudgeSpaces { .. }
            | Self::ListSpacesEverywhere { .. }
            | Self::LocateSpace { .. }
            | Self::Resolve { .. }
            | Self::ResolveCurrent { .. }
            | Self::ContainingWorktree { .. }
            | Self::FindWorktree { .. }
            | Self::WorktreeSetup { .. }
            | Self::CheckWorktreeAccess { .. }
            | Self::ResolveSet { .. }
            | Self::StatusLines { .. }
            | Self::SelectorCandidates { .. }
            | Self::SelectSpaces { .. }
            | Self::FindSpaces { .. }
            | Self::SpaceStatus { .. }
            | Self::EnterSpace { .. }
            | Self::SpaceSessions { .. }
            | Self::FollowSession { .. }
            | Self::FollowSessionEvents { .. }
            | Self::ReadSessionPage { .. }
            | Self::ReadSessionBody { .. }
            | Self::ReadSessionFile { .. }
            | Self::SpaceLog { .. }
            | Self::ListWorktrees => true,
            Self::SetSpace { .. }
            | Self::ChangeDirectory { .. }
            | Self::EnterWorktree { .. }
            | Self::ReparentSpace { .. }
            | Self::SetWorktreeAccess { .. }
            | Self::ReleaseWorktree { .. }
            | Self::SendReplica { .. }
            | Self::SyncWorktree { .. }
            | Self::TakeSyncAnswer { .. }
            | Self::WorktreeChanged { .. }
            | Self::AwaitSynced { .. }
            | Self::IssueScope { .. }
            | Self::RevokeScope { .. }
            | Self::SpaceEnvironment { .. }
            | Self::AttachSession { .. }
            | Self::WatchSpaceEvents { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListSpaces { .. }
            | Self::JudgeSpaces { .. }
            | Self::ListSpacesEverywhere { .. }
            | Self::LocateSpace { .. }
            | Self::Resolve { .. }
            | Self::ResolveCurrent { .. }
            | Self::ContainingWorktree { .. }
            | Self::FindWorktree { .. }
            | Self::WorktreeSetup { .. }
            | Self::CheckWorktreeAccess { .. }
            | Self::ResolveSet { .. }
            | Self::StatusLines { .. }
            | Self::SelectorCandidates { .. }
            | Self::SelectSpaces { .. }
            | Self::FindSpaces { .. }
            | Self::SpaceStatus { .. }
            | Self::EnterSpace { .. }
            | Self::SpaceSessions { .. }
            | Self::FollowSession { .. }
            | Self::FollowSessionEvents { .. }
            | Self::ReadSessionPage { .. }
            | Self::ReadSessionBody { .. }
            | Self::ReadSessionFile { .. }
            | Self::SpaceLog { .. }
            | Self::SpaceEnvironment { .. }
            | Self::WatchSpaceEvents { .. }
            | Self::ListWorktrees
            | Self::EnterWorktree { .. }
            | Self::SetWorktreeAccess { .. } => true,
            // A repeat sends another snapshot, which the asking machine
            // takes as the first.
            Self::SendReplica { .. } => true,
            // A resend of changes the home applied finds them taken, an
            // answer goes to its round alone, and an acknowledgment only
            // reads.
            Self::SyncWorktree { .. }
            | Self::TakeSyncAnswer { .. }
            | Self::WorktreeChanged { .. }
            | Self::AwaitSynced { .. } => true,
            // A repeat finds the space below the parent and changes nothing.
            Self::ReparentSpace { .. } => true,
            // A repeat refuses the access the first one ended, or the move
            // the first one recorded.
            Self::ReleaseWorktree { .. }
            | Self::ChangeDirectory { .. }
            | Self::SetSpace { .. }
            | Self::IssueScope { .. }
            | Self::RevokeScope { .. }
            | Self::AttachSession { .. } => false,
        }
    }
}

impl SpaceMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::WatchSpaceEvents { .. }
            | Self::FollowSession { .. }
            | Self::FollowSessionEvents { .. }
            | Self::ReadSessionBody { .. }
            | Self::AttachSession { .. } => Lifetime::Open,
            Self::ListSpaces { .. }
            | Self::JudgeSpaces { .. }
            | Self::ListSpacesEverywhere { .. }
            | Self::FindSpaces { .. }
            | Self::LocateSpace { .. }
            | Self::Resolve { .. }
            | Self::ResolveCurrent { .. }
            | Self::ContainingWorktree { .. }
            | Self::FindWorktree { .. }
            | Self::WorktreeSetup { .. }
            | Self::CheckWorktreeAccess { .. }
            | Self::ResolveSet { .. }
            | Self::StatusLines { .. }
            | Self::SelectorCandidates { .. }
            | Self::SelectSpaces { .. }
            | Self::SetSpace { .. }
            | Self::ReparentSpace { .. }
            | Self::SetWorktreeAccess { .. }
            | Self::ReleaseWorktree { .. }
            | Self::ListWorktrees
            | Self::SendReplica { .. }
            | Self::SyncWorktree { .. }
            | Self::TakeSyncAnswer { .. }
            | Self::WorktreeChanged { .. }
            | Self::AwaitSynced { .. }
            | Self::ChangeDirectory { .. }
            | Self::EnterWorktree { .. }
            | Self::IssueScope { .. }
            | Self::RevokeScope { .. }
            | Self::SpaceEnvironment { .. }
            | Self::SpaceStatus { .. }
            | Self::EnterSpace { .. }
            | Self::SpaceSessions { .. }
            | Self::ReadSessionFile { .. }
            | Self::ReadSessionPage { .. }
            | Self::SpaceLog { .. } => Lifetime::Reply,
        }
    }

    /// A request about a space's state goes to its machine. A listing, and
    /// what the caller's execution or terminal reads, stay with the caller.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SetSpace { .. }
            | Self::ReparentSpace { .. }
            | Self::SetWorktreeAccess { .. }
            | Self::ReleaseWorktree { .. }
            | Self::SendReplica { .. }
            | Self::ListSpaces { .. }
            | Self::SpaceLog { .. }
            | Self::WorktreeSetup { .. }
            | Self::CheckWorktreeAccess { .. }
            | Self::ReadSessionFile { .. }
            | Self::ReadSessionPage { .. } => Forwarding::Online,
            Self::SpaceStatus { .. } => Forwarding::Reported,
            // A body streams on a call of its own, beside the follow.
            Self::FollowSession { .. }
            | Self::FollowSessionEvents { .. }
            | Self::ReadSessionBody { .. } => Forwarding::Streamed,
            Self::AttachSession { .. } => Forwarding::Duplex,
            // Each machine judges its own spaces, which a caller's daemon
            // asks every joined machine for.
            Self::JudgeSpaces { .. }
            | Self::ListSpacesEverywhere { .. }
            | Self::FindSpaces { .. }
            | Self::LocateSpace { .. }
            | Self::Resolve { .. }
            | Self::ResolveCurrent { .. }
            | Self::ContainingWorktree { .. }
            | Self::FindWorktree { .. }
            | Self::ListWorktrees
            | Self::ResolveSet { .. }
            | Self::StatusLines { .. }
            | Self::SelectorCandidates { .. }
            | Self::SelectSpaces { .. }
            | Self::IssueScope { .. }
            | Self::RevokeScope { .. }
            | Self::SpaceEnvironment { .. }
            | Self::SpaceSessions { .. }
            | Self::EnterSpace { .. }
            | Self::ChangeDirectory { .. }
            | Self::EnterWorktree { .. }
            | Self::SyncWorktree { .. }
            | Self::TakeSyncAnswer { .. }
            | Self::WorktreeChanged { .. }
            | Self::AwaitSynced { .. }
            | Self::WatchSpaceEvents { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::SetSpace { space, .. }
            | Self::ReparentSpace { space, .. }
            | Self::SetWorktreeAccess { space, .. }
            | Self::ReleaseWorktree { space, .. }
            | Self::SendReplica {
                asked: crate::model::AskedReplica::OfSpace(space),
                ..
            }
            | Self::IssueScope { space }
            | Self::RevokeScope { space, .. }
            | Self::SpaceEnvironment { space }
            | Self::SpaceStatus { space }
            | Self::EnterSpace { space }
            | Self::SpaceSessions { space }
            | Self::FollowSession { space, .. }
            | Self::FollowSessionEvents { space, .. }
            | Self::ReadSessionPage { space, .. }
            | Self::ReadSessionBody { space, .. }
            | Self::ReadSessionFile { space, .. }
            | Self::AttachSession { space, .. } => Some(Target::Space(space)),
            Self::SpaceLog { space, .. } => space.as_ref().map(Target::Space),
            // A location is this machine's view of where a space runs.
            Self::LocateSpace { .. }
            | Self::SelectSpaces { .. }
            | Self::Resolve { .. }
            | Self::ResolveCurrent { .. }
            | Self::ContainingWorktree { .. }
            | Self::FindWorktree { .. }
            | Self::WorktreeSetup { .. }
            | Self::CheckWorktreeAccess { .. }
            | Self::ListWorktrees
            | Self::SendReplica { .. }
            | Self::SyncWorktree { .. }
            | Self::TakeSyncAnswer { .. }
            | Self::WorktreeChanged { .. }
            | Self::AwaitSynced { .. }
            | Self::ChangeDirectory { .. }
            | Self::EnterWorktree { .. }
            | Self::ResolveSet { .. }
            | Self::StatusLines { .. }
            | Self::SelectorCandidates { .. } => None,
            Self::ListSpaces { .. }
            | Self::JudgeSpaces { .. }
            | Self::ListSpacesEverywhere { .. }
            | Self::FindSpaces { .. }
            | Self::WatchSpaceEvents { .. } => None,
        }
    }
}
