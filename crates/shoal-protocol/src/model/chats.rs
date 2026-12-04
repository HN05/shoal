//! Where a chat, a space without a worktree, runs.
use super::{Repository, Workspace};
use shoal_ids::repository_ids::RepositoryId;

/// The mode of a chat recorded without one.
pub fn chat_mode() -> crate::config::modes::ModeName {
    crate::config::modes::ModeName::CHAT
}

impl super::Space {
    /// The mode its agent started in, which its restores keep: `chat` for
    /// a space without a worktree recorded without one.
    pub fn agent_mode(&self) -> crate::config::modes::ModeName {
        self.mode.clone().unwrap_or_else(chat_mode)
    }
}

/// Where a new chat runs: its repository's registered checkout, the
/// worktree of a workspace in it, or for a chat without a repository,
/// `root_dir`.
#[derive(Debug, Clone, Copy)]
pub enum ChatHome<'a> {
    Checkout(&'a Repository),
    Workspace(&'a Workspace),
    Root(&'a std::path::Path),
}

impl<'a> ChatHome<'a> {
    /// The directory the chat's agent runs in.
    pub fn path(self) -> &'a std::path::Path {
        match self {
            Self::Checkout(repository) => &repository.path,
            Self::Workspace(workspace) => &workspace.path,
            Self::Root(root) => root,
        }
    }

    /// The chat's repository; none at `root_dir`.
    pub fn repository_id(self) -> Option<&'a RepositoryId> {
        match self {
            Self::Checkout(repository) => Some(&repository.id),
            Self::Workspace(workspace) => Some(workspace.repository_id()),
            Self::Root(_) => None,
        }
    }

    /// The name a new chat here in `mode` takes when neither its start nor
    /// its issue names it: after the workspace whose worktree it runs in,
    /// the repository whose checkout it runs in and its mode, or its mode.
    pub fn chat_name(self, mode: &crate::config::modes::ModeName) -> String {
        match self {
            Self::Checkout(repository) => {
                format!("{} {mode}", repository.display_name())
            }
            Self::Workspace(workspace) => format!("{} chat", workspace.name),
            Self::Root(_) => mode.to_string(),
        }
    }

    pub fn workspace(self) -> Option<&'a Workspace> {
        match self {
            Self::Checkout(_) | Self::Root(_) => None,
            Self::Workspace(workspace) => Some(workspace),
        }
    }
}
