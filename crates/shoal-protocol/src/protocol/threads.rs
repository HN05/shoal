use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};
use crate::code::NewCodeRef;
use crate::item_numbers::ItemNumber;
use crate::space_names::SpaceSelector;
use crate::threads::{
    CloseCause, NewPost, Resolving, ThreadKind, ThreadNumber, ThreadOpening, ThreadState,
};
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadMethod {
    /// Open a thread with the space `to` names, else with the caller's
    /// coordinator or the user. Without a kind, it joins the caller's
    /// pending review of the holder, else it is a question.
    OpenThread {
        #[serde(flatten)]
        opening: ThreadOpening,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ThreadKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<SpaceSelector>,
        /// The space the user acts as, as a session in it that Shoal did
        /// not start does; a scoped caller acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
        /// The user's working directory, where the text's `[[selector]]`
        /// references resolve as the user's selectors do; a scoped
        /// caller's resolve in its own space.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
    },
    /// Open a comment of the caller's pending review of the workspace for a
    /// caller of another machine. The workspace's machine keeps the review
    /// and numbers the comment. Answered with the thread, or `ok` without
    /// such a review.
    OpenComment {
        workspace: SpaceSelector,
        #[serde(flatten)]
        opening: ThreadOpening,
    },
    /// Close the open threads here that the space `opener` of the sending
    /// machine opened or holds, with its review comments, as that machine
    /// closes its own. A removal also cancels its pending reviews here. Only
    /// another machine's daemon sends it.
    CloseOpened {
        opener: SpaceId,
        cause: CloseCause,
    },
    /// Reopen the threads here that closing them for `cause` closed, as
    /// `done --undo` and a restore of the space `opener` reopen its own.
    ReopenOpened {
        opener: SpaceId,
        cause: CloseCause,
    },
    Post {
        thread: ThreadNumber,
        post: Box<NewPost>,
        /// Files to send with it by absolute path, which the daemon copies.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::files::NewFile>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        code: Vec<NewCodeRef>,
        /// Edits it points at, bare numbers of the space it is posted
        /// from.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        edits: Vec<crate::edits::EditNumber>,
        /// The key of the thread `thread` must name, as a caller that holds
        /// the thread checks; another thread at that number refuses it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<i64>,
        /// The space the user acts as, as a session in it that Shoal did
        /// not start does; a scoped caller acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
        /// The user's working directory, where the text's `[[selector]]`
        /// references resolve as the user's selectors do; a scoped
        /// caller's resolve in its own space.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
    },
    /// The caller's agent posts in the thread in its conversation this
    /// turn: the turn's final message becomes the post. Answered with the
    /// mark and the one it replaced.
    PostInChat {
        space: SpaceSelector,
        thread: ThreadNumber,
    },
    /// The user replied in the conversation of the caller's agent with
    /// `prompt`, which answers the posts its agent made there.
    RepliedInChat {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    /// Give the caller's role in the thread to the space `to` names, else
    /// to the caller's coordinator or the user. The caller's space stays
    /// linked to it unless `unlink`.
    ForwardThread {
        thread: ThreadNumber,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unlink: bool,
        /// The space the user acts as, as a session in it that Shoal did
        /// not start does; a scoped caller acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
        /// The user's working directory, where the text's `[[selector]]`
        /// references resolve as the user's selectors do; a scoped
        /// caller's resolve in its own space.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
    },
    /// Bring the spaces `spaces` names, space 0 for the user, into the
    /// thread as participants, with `note` as the post that names them.
    InviteToThread {
        thread: ThreadNumber,
        spaces: Vec<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// The space the user acts as, as a session in it that Shoal did
        /// not start does; a scoped caller acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
        /// The user's working directory, where the text's `[[selector]]`
        /// references resolve as the user's selectors do; a scoped
        /// caller's resolve in its own space.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
    },
    /// Keep the thread whatever its holders, as the caller's hold with
    /// `reason`, until the caller releases it.
    HoldThread {
        thread: ThreadNumber,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Release the caller's hold on the thread. Answered with the thread.
    ReleaseThread {
        thread: ThreadNumber,
    },
    ResolveThread {
        thread: ThreadNumber,
        #[serde(flatten)]
        resolving: Resolving,
        /// The key of the thread `thread` must name, as a caller that holds
        /// the thread checks; another thread at that number refuses it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<i64>,
        /// The space the user acts as, as a session in it that Shoal did
        /// not start does; a scoped caller acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
    },
    ListThreads {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        state: ThreadState,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        for_user: bool,
    },
    ShowThread {
        thread: ThreadNumber,
    },
    /// The post whose surface the caller's answer in the thread takes:
    /// the latest surface across from the side the caller posts on.
    AnsweredOffer {
        thread: ThreadNumber,
        /// The space a process without a token runs in, which answers as
        /// it, as a post's `from` does.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
    },
    LinkThread {
        space: SpaceSelector,
        thread: ItemNumber,
    },
    UnlinkThread {
        space: SpaceSelector,
        thread: ItemNumber,
    },
    SwitchThread {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadNumber>,
    },
    CurrentThread {
        space: SpaceSelector,
    },
    AddEdits {
        thread: ThreadNumber,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        edits: Vec<crate::edits::EditNumber>,
    },
    RemoveEdits {
        thread: ThreadNumber,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        edits: Vec<crate::edits::EditNumber>,
    },
    /// Long-lived: the thread `item` of `space` once the other side of the
    /// post `after` posts, or it is resolved. With its `key`, the thread of
    /// that key, wherever a new opener numbered it since.
    AwaitPost {
        space: SpaceSelector,
        item: u32,
        after: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<i64>,
    },
}

impl ThreadMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::AwaitPost { .. } => Lifetime::Resumed,
            Self::OpenThread { .. }
            | Self::OpenComment { .. }
            | Self::CloseOpened { .. }
            | Self::ReopenOpened { .. }
            | Self::Post { .. }
            | Self::PostInChat { .. }
            | Self::RepliedInChat { .. }
            | Self::ForwardThread { .. }
            | Self::InviteToThread { .. }
            | Self::HoldThread { .. }
            | Self::ReleaseThread { .. }
            | Self::ResolveThread { .. }
            | Self::ListThreads { .. }
            | Self::ShowThread { .. }
            | Self::AnsweredOffer { .. }
            | Self::LinkThread { .. }
            | Self::UnlinkThread { .. }
            | Self::SwitchThread { .. }
            | Self::CurrentThread { .. }
            | Self::AddEdits { .. }
            | Self::RemoveEdits { .. } => Lifetime::Reply,
        }
    }
}

impl ThreadMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListThreads { .. }
            | Self::ShowThread { .. }
            | Self::AnsweredOffer { .. }
            | Self::CurrentThread { .. } => true,
            Self::OpenThread { .. }
            | Self::OpenComment { .. }
            | Self::CloseOpened { .. }
            | Self::ReopenOpened { .. }
            | Self::Post { .. }
            | Self::PostInChat { .. }
            | Self::RepliedInChat { .. }
            | Self::ForwardThread { .. }
            | Self::InviteToThread { .. }
            | Self::HoldThread { .. }
            | Self::ReleaseThread { .. }
            | Self::ResolveThread { .. }
            | Self::LinkThread { .. }
            | Self::UnlinkThread { .. }
            | Self::SwitchThread { .. }
            | Self::AddEdits { .. }
            | Self::RemoveEdits { .. }
            | Self::AwaitPost { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListThreads { .. }
            | Self::ShowThread { .. }
            | Self::AnsweredOffer { .. }
            | Self::CurrentThread { .. }
            | Self::AwaitPost { .. } => true,
            Self::OpenThread { .. }
            | Self::OpenComment { .. }
            | Self::CloseOpened { .. }
            | Self::ReopenOpened { .. }
            | Self::Post { .. }
            | Self::PostInChat { .. }
            | Self::RepliedInChat { .. }
            | Self::ForwardThread { .. }
            | Self::InviteToThread { .. }
            | Self::HoldThread { .. }
            | Self::ReleaseThread { .. }
            | Self::ResolveThread { .. }
            | Self::LinkThread { .. }
            | Self::UnlinkThread { .. }
            | Self::SwitchThread { .. }
            | Self::AddEdits { .. }
            | Self::RemoveEdits { .. } => false,
        }
    }
}

impl ThreadMethod {
    /// A post goes to the machine the thread is numbered on, waiting for it
    /// while it is offline. What the caller's agent posts in its own
    /// conversation is its hooks' report, which stays here.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Post { .. } | Self::CloseOpened { .. } | Self::ReopenOpened { .. } => {
                Forwarding::Queued
            }
            Self::OpenThread { .. }
            | Self::OpenComment { .. }
            | Self::ForwardThread { .. }
            | Self::InviteToThread { .. }
            | Self::HoldThread { .. }
            | Self::ReleaseThread { .. }
            | Self::ResolveThread { .. }
            | Self::ListThreads { .. }
            | Self::ShowThread { .. }
            | Self::AnsweredOffer { .. }
            | Self::LinkThread { .. }
            | Self::UnlinkThread { .. }
            | Self::SwitchThread { .. }
            | Self::CurrentThread { .. }
            | Self::AddEdits { .. }
            | Self::RemoveEdits { .. } => Forwarding::Online,
            Self::AwaitPost { .. } => Forwarding::Streamed,
            Self::PostInChat { .. } | Self::RepliedInChat { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            // A thread a space opens is numbered in its own space, and one
            // the user opens in the space it is opened with.
            Self::OpenThread { from: None, to, .. } => to.as_ref().map(Target::Acting),
            Self::OpenThread { from: Some(_), .. } => None,
            Self::Post { thread, .. }
            | Self::ForwardThread { thread, .. }
            | Self::InviteToThread { thread, .. }
            | Self::HoldThread { thread, .. }
            | Self::ReleaseThread { thread }
            | Self::ResolveThread { thread, .. }
            | Self::ShowThread { thread }
            | Self::AnsweredOffer { thread, .. } => thread.full().map(Target::Item),
            Self::OpenComment { workspace, .. } => Some(Target::Space(workspace)),
            // The machine that keeps them is the one asked.
            Self::CloseOpened { .. } | Self::ReopenOpened { .. } => None,
            Self::PostInChat { space, .. }
            | Self::RepliedInChat { space, .. }
            | Self::LinkThread { space, .. }
            | Self::UnlinkThread { space, .. }
            | Self::AwaitPost { space, .. }
            | Self::SwitchThread { space, .. }
            | Self::CurrentThread { space } => Some(Target::Space(space)),
            Self::ListThreads { space, .. } => space.as_ref().map(Target::Space),
            // Edits are recorded on the machine of their space's worktree.
            Self::AddEdits { space, .. } | Self::RemoveEdits { space, .. } => {
                space.as_ref().map(Target::Space)
            }
        }
    }
}
