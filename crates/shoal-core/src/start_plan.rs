use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use std::path::PathBuf;

use anyhow::Result;

use crate::{
    model::{QueueRequest, QueuedStart},
    protocol::{
        CreationOptions, PullHead,
        operations::{QueuedLaunch, WorkspaceStart},
    },
    terminal::PlaceName,
};
use shoal_protocol::space_names::SpaceSelector;

mod place;
pub use place::open_place;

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

pub fn queued_agent_request<P: crate::model::RepositoryPart>(
    space: &crate::model::Space<P>,
    mut launch: QueuedLaunch,
    pr: Option<crate::forge::items::reference::ItemInput>,
    inherited: &crate::env::Environment,
) -> QueueRequest {
    let detached = || crate::terminal::detached_start_environment(None, inherited);
    let env = (launch.env.take()).unwrap_or_else(detached);
    QueueRequest {
        name: space.name.clone(),
        start: QueuedStart { launch, pr },
        env,
        space: SpaceSelector::id(&space.id),
        blockers: Vec::new(),
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PlaceHandoff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation: Option<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PlacePlan {
    pub space: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_name: Option<PlaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_entry: Option<QueueEntryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<PlaceHandoff>,
    /// A file the worker removes once it runs, by which the process that
    /// opened the place learns that the place ran its command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran: Option<std::path::PathBuf>,
}

impl PlacePlan {
    pub fn new(space: &SpaceId, entry: Option<&QueueEntryId>) -> Self {
        Self {
            space: space.clone(),
            place_name: None,
            queue_entry: entry.cloned(),
            handoff: None,
            ran: None,
        }
    }

    pub fn report_running(&self) {
        if let Some(ran) = &self.ran {
            let _ = std::fs::remove_file(ran);
        }
    }

    pub(crate) fn label(&self, space: &crate::model::Space) -> String {
        match (&self.place_name, space.to_workspace()) {
            (Some(place), Some(workspace)) => {
                place.render(workspace.branch_or_name(), &workspace.name)
            }
            _ => space.name.to_string(),
        }
    }
}

#[cfg(test)]
mod tests;
