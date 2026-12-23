use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;

use super::{Forwarding, Lifetime, Target};
use crate::base64_bytes::Base64;
use crate::forge::download::Download;
use crate::space_names::SpaceSelector;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemMethod {
    LinkItem {
        space: SpaceSelector,
        kind: crate::forge::items::link::LinkKind,
        item: crate::forge::items::reference::ItemInput,
        relation: crate::model::Relation,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "crate::links::issue::Claim::is_sole")]
        claim: crate::links::issue::Claim,
    },
    /// Link the issues, opened and related items a moved space carries,
    /// each assigned issue as the account it was assigned as.
    RelinkSpace {
        space: SpaceSelector,
        links: crate::model::SpaceLinks,
    },
    UnlinkItems {
        space: SpaceSelector,
        relation: crate::model::Relation,
        kind: Option<crate::forge::items::link::LinkKind>,
        item: Option<crate::forge::items::reference::ItemInput>,
    },
    SetPr {
        space: SpaceSelector,
        #[serde(flatten)]
        action: crate::links::pr::Action,
    },
    PrWait {
        workspace: SpaceSelector,
        timeout_secs: Option<u64>,
    },
    WatchItems {
        space: SpaceSelector,
        selection: crate::forge::items::link::Selection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<RepositoryId>,
        timeout_secs: Option<u64>,
    },
    CheckOpenPull {
        workspace: SpaceSelector,
        labels: Vec<String>,
    },
    OpenPull {
        workspace: SpaceSelector,
        options: crate::forge::items::create::PullOptions,
        /// The `push` permission held back the branch's push, which approving
        /// the PR runs first.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push_held: bool,
        /// The PR opening this request carries out, which records the PR
        /// once it is posted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opening: Option<i64>,
    },
    RevertPull {
        space: SpaceSelector,
        item: Option<crate::forge::items::reference::ItemInput>,
        options: crate::forge::items::create::PullOptions,
    },
    OpenIssue {
        #[serde(flatten)]
        target: RepoTarget,
        issue: crate::forge::items::create::NewIssue,
        link: bool,
        /// The issues and PRs that block the new issue, recorded once it is
        /// open.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blockers: Vec<crate::forge::items::reference::ItemInput>,
    },
    /// Add and remove blockers of the issue `item` names in the target
    /// repository, or of the space's linked issue.
    EditIssueBlockers {
        #[serde(flatten)]
        target: RepoTarget,
        item: Option<crate::forge::items::reference::ItemInput>,
        changes: crate::forge::items::dependency::BlockerChanges,
    },
    /// Add and remove sub-issues of the issue `item` names in the target
    /// repository, or of the space's linked issue.
    EditSubIssues {
        #[serde(flatten)]
        target: RepoTarget,
        item: Option<crate::forge::items::reference::ItemInput>,
        changes: crate::forge::items::sub_issue::SubIssueChanges,
    },
    MergeWarning {
        #[serde(flatten)]
        target: RepoTarget,
        item: Option<crate::forge::items::reference::ItemInput>,
    },
    /// Answered with `pull_merge` for a merge, an automatic merge or its
    /// cancellation, and with `item` for other actions.
    ItemAction {
        #[serde(flatten)]
        target: RepoTarget,
        kind: crate::forge::items::link::ItemKind,
        item: Option<crate::forge::items::reference::ItemInput>,
        action: crate::forge::items::action::Action,
        /// For a merge, the warning the user confirmed, which the merge
        /// must still have; without it, a merge goes ahead whatever it
        /// warns about.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirmed: Option<crate::model::ConfirmedWarning>,
    },
    /// Issues or PRs of the target repository that `search` matches,
    /// answered in one or more `items` frames and then `ok`.
    ListItems {
        #[serde(flatten)]
        target: RepoTarget,
        kind: crate::forge::items::link::ItemKind,
        search: crate::forge::items::list::Search,
    },
    /// The labels of the target repository, answered in one or more
    /// `labels` frames and then `ok`.
    Labels {
        #[serde(flatten)]
        target: RepoTarget,
    },
    /// Create or edit one of the target repository's own labels, or
    /// propose the change where the `labels` permission asks approval.
    ChangeLabel {
        #[serde(flatten)]
        target: RepoTarget,
        change: crate::links::label::LabelChange,
    },
    /// Plan or make the deletion of one of the target repository's own
    /// labels, or propose it where the `labels` permission asks approval.
    DeleteLabel {
        #[serde(flatten)]
        target: RepoTarget,
        step: crate::links::label::DeletionStep,
    },
    /// Who the PR `item` names in the target repository, or the space's
    /// linked PR, can ask for a review, answered in one or more `reviewers`
    /// frames and then `ok`.
    Reviewers {
        #[serde(flatten)]
        target: RepoTarget,
        item: Option<crate::forge::items::reference::ItemInput>,
    },
    /// The selected issues and PRs as the forge reports them, with the logs
    /// of failed checks, answered as pieces of the JSON of
    /// [`crate::views::Viewed`] in one or more `view_pieces` frames
    /// and then `ok`.
    ViewItems {
        #[serde(flatten)]
        target: RepoTarget,
        selection: crate::forge::items::link::Selection,
        comments: bool,
    },
    /// A request to the forge API of the target repository, answered with
    /// the response's JSON text in one or more `api_response` frames and
    /// then `ok`.
    ForgeApi {
        #[serde(flatten)]
        target: RepoTarget,
        request: crate::forge::raw::RawRequest,
    },
    /// A file on the forge of the target repository, answered with its
    /// content type and bytes in one or more `downloaded` frames and then
    /// `ok`.
    ForgeDownload {
        #[serde(flatten)]
        target: RepoTarget,
        url: String,
    },
    Capabilities {
        #[serde(flatten)]
        target: RepoTarget,
    },
    Reactions {
        #[serde(flatten)]
        target: RepoTarget,
    },
    /// The review thread of the post `post` of a PR.
    ReviewThread {
        #[serde(flatten)]
        target: RepoTarget,
        item: Option<crate::forge::items::reference::ItemInput>,
        post: u32,
    },
    /// The kind of the item numbered `number` in the target repository: in
    /// a space's own, that of the linked item with that number, otherwise
    /// the kind the forge reports.
    NumberKind {
        #[serde(flatten)]
        target: RepoTarget,
        number: u64,
    },
    /// The open issue `item` names in the context's repository, by number
    /// or URL, or with `closed` one in any state, answered as pieces of the
    /// JSON of [`crate::forge::items::issue::IssueDetails`] in one or more
    /// `view_pieces` frames and then `ok`.
    IssueDetails {
        #[serde(flatten)]
        context: ItemContext,
        item: crate::forge::items::reference::ItemInput,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closed: bool,
    },
    /// The open issues the forge records as blocking the issue `item` names
    /// in the context's repository, answered in one or more `blockers`
    /// frames and then `ok`.
    IssueBlockers {
        #[serde(flatten)]
        context: ItemContext,
        item: crate::forge::items::reference::ItemInput,
    },
    PullRequest {
        #[serde(flatten)]
        context: ItemContext,
        item: crate::forge::items::reference::ItemInput,
    },
    /// Linked items, or an explicit one, for the client to look up; with
    /// `elsewhere`, also an issue, PR or CI run of another repository by its
    /// URL. Outside a space's own repository, where nothing is linked, only
    /// a number or URL selects an item.
    SelectItems {
        #[serde(flatten)]
        target: RepoTarget,
        selection: crate::forge::items::link::Selection,
        #[serde(default)]
        elsewhere: bool,
    },
}

/// A piece of a downloaded file, sent in order: its content type, if the
/// forge named one, then its bytes in pieces that each fit a frame.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DownloadPiece {
    ContentType(String),
    Bytes(Base64),
}

impl DownloadPiece {
    pub fn split(download: Download) -> Vec<Self> {
        const PIECE_BYTES: usize = super::MAX_FRAME / 4 * 3 / 2;
        let content_type = download.content_type.map(Self::ContentType);
        let bytes = download
            .bytes
            .chunks(PIECE_BYTES)
            .map(|chunk| Self::Bytes(Base64::encode(chunk)));
        content_type.into_iter().chain(bytes).collect()
    }

    pub fn join(pieces: Vec<Self>) -> Result<Download> {
        let mut download = Download {
            content_type: None,
            bytes: Vec::new(),
        };
        for piece in pieces {
            match piece {
                Self::ContentType(content_type) => download.content_type = Some(content_type),
                Self::Bytes(bytes) => download.bytes.extend(
                    bytes
                        .decode()
                        .context("the daemon sent an invalid file piece")?,
                ),
            }
        }
        Ok(download)
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ViewPiece(pub String);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemContext {
    /// The space acting in its own repository. A chat without one acts in
    /// the registered checkout of `repository`, which counts as its own.
    Space {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<RepositoryId>,
    },
    Checkout(RepositoryId),
}

impl ItemContext {
    pub fn space(space: SpaceSelector) -> Self {
        Self::Space {
            space,
            repository: None,
        }
    }
}

/// The repository a request about issues, PRs or CI runs acts in: the one
/// `repository` names, as OWNER/NAME on the forge of the context's
/// repository or by URL on any forge, else the one an item's, run's or
/// workflow's URL names, else the context's own. A request without a
/// context comes from nowhere, which a URL makes enough.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RepoTarget {
    #[serde(flatten)]
    pub context: Option<ItemContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
}

impl From<ItemContext> for RepoTarget {
    fn from(context: ItemContext) -> Self {
        Self {
            context: Some(context),
            repository: None,
        }
    }
}

impl ItemMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::PrWait { .. } | Self::WatchItems { .. } => Lifetime::Resumed,
            Self::LinkItem { .. }
            | Self::RelinkSpace { .. }
            | Self::UnlinkItems { .. }
            | Self::SetPr { .. }
            | Self::CheckOpenPull { .. }
            | Self::OpenPull { .. }
            | Self::RevertPull { .. }
            | Self::OpenIssue { .. }
            | Self::EditIssueBlockers { .. }
            | Self::EditSubIssues { .. }
            | Self::MergeWarning { .. }
            | Self::ItemAction { .. }
            | Self::ListItems { .. }
            | Self::Labels { .. }
            | Self::ChangeLabel { .. }
            | Self::DeleteLabel { .. }
            | Self::Reviewers { .. }
            | Self::ViewItems { .. }
            | Self::ForgeApi { .. }
            | Self::ForgeDownload { .. }
            | Self::Capabilities { .. }
            | Self::Reactions { .. }
            | Self::ReviewThread { .. }
            | Self::NumberKind { .. }
            | Self::IssueDetails { .. }
            | Self::IssueBlockers { .. }
            | Self::PullRequest { .. }
            | Self::SelectItems { .. } => Lifetime::Reply,
        }
    }
}

impl ItemMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListItems { .. }
            | Self::Labels { .. }
            | Self::Reviewers { .. }
            | Self::Capabilities { .. }
            | Self::Reactions { .. }
            | Self::ReviewThread { .. }
            | Self::NumberKind { .. }
            | Self::IssueDetails { .. }
            | Self::IssueBlockers { .. }
            | Self::PullRequest { .. }
            | Self::ViewItems { .. }
            | Self::ForgeDownload { .. } => true,
            Self::LinkItem { .. }
            | Self::RelinkSpace { .. }
            | Self::UnlinkItems { .. }
            | Self::SetPr { .. }
            | Self::PrWait { .. }
            | Self::WatchItems { .. }
            | Self::CheckOpenPull { .. }
            | Self::OpenPull { .. }
            | Self::RevertPull { .. }
            | Self::OpenIssue { .. }
            | Self::ChangeLabel { .. }
            | Self::DeleteLabel { .. }
            | Self::EditIssueBlockers { .. }
            | Self::EditSubIssues { .. }
            | Self::MergeWarning { .. }
            | Self::ItemAction { .. }
            | Self::ForgeApi { .. }
            | Self::SelectItems { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CheckOpenPull { .. }
            | Self::ListItems { .. }
            | Self::Labels { .. }
            | Self::Reviewers { .. }
            | Self::Capabilities { .. }
            | Self::Reactions { .. }
            | Self::ReviewThread { .. }
            | Self::NumberKind { .. }
            | Self::IssueDetails { .. }
            | Self::IssueBlockers { .. }
            | Self::PullRequest { .. }
            | Self::ViewItems { .. }
            | Self::ForgeDownload { .. }
            | Self::PrWait { .. }
            | Self::WatchItems { .. }
            | Self::MergeWarning { .. }
            | Self::SelectItems { .. } => true,
            Self::LinkItem { .. }
            | Self::RelinkSpace { .. }
            | Self::UnlinkItems { .. }
            | Self::SetPr { .. }
            | Self::OpenPull { .. }
            | Self::RevertPull { .. }
            | Self::OpenIssue { .. }
            | Self::ChangeLabel { .. }
            | Self::DeleteLabel { .. }
            | Self::EditIssueBlockers { .. }
            | Self::EditSubIssues { .. }
            | Self::ItemAction { .. }
            | Self::ForgeApi { .. } => false,
        }
    }
}

impl ItemMethod {
    /// A wait's answer comes as its space's machine writes it, and a moved
    /// space's links are relinked where it arrives.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::LinkItem { .. }
            | Self::UnlinkItems { .. }
            | Self::SetPr { .. }
            | Self::CheckOpenPull { .. }
            | Self::OpenPull { .. }
            | Self::RevertPull { .. }
            | Self::OpenIssue { .. }
            | Self::EditIssueBlockers { .. }
            | Self::EditSubIssues { .. }
            | Self::MergeWarning { .. }
            | Self::ItemAction { .. }
            | Self::ListItems { .. }
            | Self::Labels { .. }
            | Self::ChangeLabel { .. }
            | Self::DeleteLabel { .. }
            | Self::Reviewers { .. }
            | Self::ViewItems { .. }
            | Self::ForgeApi { .. }
            | Self::ForgeDownload { .. }
            | Self::Capabilities { .. }
            | Self::Reactions { .. }
            | Self::ReviewThread { .. }
            | Self::NumberKind { .. }
            | Self::IssueDetails { .. }
            | Self::IssueBlockers { .. }
            | Self::PullRequest { .. }
            | Self::SelectItems { .. } => Forwarding::Online,
            Self::PrWait { .. } | Self::WatchItems { .. } => Forwarding::Streamed,
            Self::RelinkSpace { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::LinkItem { space, .. }
            | Self::RelinkSpace { space, .. }
            | Self::UnlinkItems { space, .. }
            | Self::SetPr { space, .. }
            | Self::WatchItems { space, .. }
            | Self::RevertPull { space, .. } => Some(Target::Space(space)),
            Self::CheckOpenPull { workspace, .. }
            | Self::PrWait { workspace, .. }
            | Self::OpenPull { workspace, .. } => Some(Target::Space(workspace)),
            Self::OpenIssue { target, .. }
            | Self::EditIssueBlockers { target, .. }
            | Self::EditSubIssues { target, .. }
            | Self::MergeWarning { target, .. }
            | Self::ItemAction { target, .. }
            | Self::ListItems { target, .. }
            | Self::Labels { target }
            | Self::ChangeLabel { target, .. }
            | Self::DeleteLabel { target, .. }
            | Self::Reviewers { target, .. }
            | Self::ViewItems { target, .. }
            | Self::ForgeApi { target, .. }
            | Self::ForgeDownload { target, .. }
            | Self::Capabilities { target }
            | Self::Reactions { target }
            | Self::ReviewThread { target, .. }
            | Self::NumberKind { target, .. }
            | Self::SelectItems { target, .. } => target.named_space().map(Target::Space),
            Self::IssueDetails { context, .. }
            | Self::IssueBlockers { context, .. }
            | Self::PullRequest { context, .. } => context.named_space().map(Target::Space),
        }
    }
}
