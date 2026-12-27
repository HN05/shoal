use std::path::PathBuf;

use anyhow::Result;

use crate::protocol::{CreationOptions, PullHead, operations::WorkspaceStart};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Creation {
    pub path: Option<PathBuf>,
    pub branch: Option<String>,
    pub existing: Option<String>,
    pub base: Option<String>,
    pub git_profile: Option<String>,
    #[serde(default)]
    pub pr: Option<crate::forge::items::reference::ItemInput>,
    #[serde(default)]
    pub options: CreationOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_head: Option<PullHead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<CopyCreation>,
    /// `branch` is the user's own name, which the new branch takes exactly
    /// or is refused, rather than a name Shoal derived and may suffix.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub typed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<shoal_refs::CommitId>,
    /// At `base` without a branch, for a mode whose workspaces have none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_commit: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct CopyCreation {
    pub source: crate::protocol::CopySource,
    pub name: String,
}

impl Creation {
    pub fn unsettled(&self) -> bool {
        !self.at_commit
            && self.branch.is_none()
            && self.existing.is_none()
            && self.pull_head.is_none()
            && self.copy.is_none()
    }

    /// Whether the agent can open the worktree itself: the start's issue
    /// alone names the new branch, and nothing says how to open it.
    pub fn agent_can_open(&self) -> bool {
        let Self {
            path,
            branch,
            existing,
            base: _,
            git_profile,
            pr,
            options,
            pull_head,
            copy,
            typed,
            files,
            at_commit,
        } = self;
        let new_branch = branch.is_some() && !typed && !at_commit;
        let elsewhere = existing.is_some() || pr.is_some() || pull_head.is_some();
        let copies = copy.is_some() || files.is_some();
        let opened_with = path.is_some() || git_profile.is_some() || options.skip_setup;
        new_branch && !elsewhere && !copies && !opened_with
    }

    /// The agent names the branch in the issue's place.
    pub fn left_to_agent(self) -> Self {
        Self {
            branch: None,
            ..self
        }
    }
}

/// What a start does about the worktree of its space.
#[derive(Debug, PartialEq, Eq)]
pub enum Planned<W> {
    Opens(W),
    /// None yet. One the space adds builds on `base`.
    Left {
        base: Option<String>,
    },
}

impl<W> Default for Planned<W> {
    fn default() -> Self {
        Self::NONE
    }
}

impl<W> Planned<W> {
    pub const NONE: Self = Self::Left { base: None };

    pub fn opened(&self) -> Option<&W> {
        match self {
            Self::Opens(worktree) => Some(worktree),
            Self::Left { .. } => None,
        }
    }

    pub fn opened_mut(&mut self) -> Option<&mut W> {
        match self {
            Self::Opens(worktree) => Some(worktree),
            Self::Left { .. } => None,
        }
    }
}

pub struct Opening {
    pub start: WorkspaceStart,
    pub base: Option<String>,
    pub path: Option<PathBuf>,
    pub git_profile: Option<String>,
    pub options: CreationOptions,
    pub pr: Option<crate::forge::items::reference::ItemInput>,
    pub files: Option<shoal_refs::CommitId>,
}

impl Creation {
    pub fn opening(self) -> Result<Opening> {
        let Self {
            path,
            branch,
            existing,
            base,
            git_profile,
            pr,
            options,
            pull_head,
            copy,
            typed,
            files,
            at_commit,
        } = self;
        let start = match (pull_head, existing, copy) {
            _ if at_commit => WorkspaceStart::Commit,
            (Some(head), ..) => WorkspaceStart::PullHead {
                url: match &pr {
                    Some(crate::forge::items::reference::ItemInput::Url(url)) => url.clone(),
                    _ => anyhow::bail!("a PR head needs its PR's URL"),
                },
                head,
            },
            (None, Some(branch), _) => WorkspaceStart::Branch(branch),
            (None, None, Some(copy)) => WorkspaceStart::Copy {
                source: copy.source,
                branch,
                typed,
            },
            (None, None, None) => {
                let branch = anyhow::Context::context(branch, "a branch name is required")?;
                match typed {
                    true => WorkspaceStart::Typed(branch),
                    false => WorkspaceStart::Name(branch),
                }
            }
        };
        Ok(Opening {
            start,
            base,
            path,
            git_profile,
            options,
            pr,
            files,
        })
    }
}

#[cfg(test)]
mod tests;
