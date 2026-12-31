use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    model::{Repository, Space, Workspace},
    protocol::ItemContext,
    space_names::SpaceSelector,
};
use shoal_refs::BranchName;

pub struct LinkSpace {
    pub space: Space,
    repository: RepositoryId,
    acting_in: Option<PathBuf>,
    origin_in: Option<PathBuf>,
}

impl std::ops::Deref for LinkSpace {
    type Target = Space;

    fn deref(&self) -> &Space {
        &self.space
    }
}

impl From<Workspace> for LinkSpace {
    fn from(workspace: Workspace) -> Self {
        let repository = workspace.repository_id().clone();
        Self {
            space: workspace.into(),
            repository,
            acting_in: None,
            origin_in: None,
        }
    }
}

impl LinkSpace {
    pub fn own(space: Space) -> Result<Self> {
        let repository =
            (space.repository_id().cloned()).with_context(|| no_own_repository(&space.name))?;
        Ok(Self {
            space,
            repository,
            acting_in: None,
            origin_in: None,
        })
    }

    pub fn acting_in(space: Space, checkout: Repository) -> Self {
        Self {
            space,
            repository: checkout.id,
            acting_in: Some(checkout.path),
            origin_in: None,
        }
    }

    pub fn origin_in(self, checkout: PathBuf) -> Self {
        Self {
            origin_in: Some(checkout),
            ..self
        }
    }

    pub fn repository_id(&self) -> &RepositoryId {
        &self.repository
    }

    pub fn keeps_links(&self) -> bool {
        self.space.repository_id().is_some()
    }

    pub fn branch(&self) -> Option<&str> {
        (self.worktree()).and_then(|worktree| worktree.branch().map(BranchName::as_str))
    }

    pub fn item_context(&self) -> ItemContext {
        ItemContext::Space {
            space: SpaceSelector::id(&self.id),
            repository: (self.acting_in.as_ref()).map(|_| self.repository.clone()),
        }
    }

    pub fn origin_path(&self) -> &Path {
        (self.acting_in.as_deref())
            .or(self.origin_in.as_deref())
            .unwrap_or_else(|| self.workdir.path())
    }
}

fn no_own_repository(name: &shoal_protocol::space_names::SpaceName) -> String {
    format!(
        "space {name} has no repository of its own; name the repository with --repo or an issue \
         or PR URL"
    )
}
