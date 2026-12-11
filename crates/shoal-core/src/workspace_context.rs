use std::path::Path;

use crate::model::Workspace;
use anyhow::{Result, ensure};

use crate::{fsutil::current_dir::current_directory, scoping::Scoping};
use shoal_protocol::space_names::SpaceSelector;

#[derive(Clone, Copy)]
pub enum ScopeOrder {
    BeforeDirectory,
    AfterDirectory,
}

impl ScopeOrder {
    pub(crate) fn reads_directory(self, scoping: Scoping) -> bool {
        !(scoping == Scoping::Scoped && matches!(self, Self::BeforeDirectory))
    }
}

#[derive(Debug)]
pub struct NoCurrentWorkspace;

impl std::fmt::Display for NoCurrentWorkspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("name a workspace, such as s12, or `.` for the one this directory is in")
    }
}

impl std::error::Error for NoCurrentWorkspace {}

/// The workspace a scoped caller acts for, which it lists first among
/// `workspaces`; none for the user, whose terminal never selects one by
/// its directory.
pub fn own(workspaces: &[Workspace], scoping: Scoping) -> Option<&Workspace> {
    match scoping {
        Scoping::Scoped => workspaces.first(),
        Scoping::Unscoped => None,
    }
}

/// The workspace a process that works in a worktree acts for, such as a
/// push's gate or an agent's hook: the one whose worktree holds its
/// directory, or its scope's, in `order`.
pub fn current(
    workspaces: &[Workspace],
    order: ScopeOrder,
    scoping: Scoping,
) -> Result<Option<&Workspace>> {
    let cwd = match order.reads_directory(scoping) {
        true => current_directory()?,
        false => None,
    };
    let context = WorkspaceContext::from_directory(workspaces, cwd.as_deref());
    if let Some(workspace) = context.resolve(None, scoping, order) {
        return Ok(Some(workspace));
    }
    ensure!(
        scoping == Scoping::Unscoped,
        "scoped workspace is unavailable"
    );
    Ok(None)
}

pub fn of_directory(workspaces: &[Workspace], scoping: Scoping) -> Result<Option<&Workspace>> {
    if scoping == Scoping::Scoped {
        return Ok(None);
    }
    let cwd = current_directory()?;
    let context = WorkspaceContext::from_directory(workspaces, cwd.as_deref());
    Ok(context.resolve(None, Scoping::Unscoped, ScopeOrder::BeforeDirectory))
}

pub struct WorkspaceContext<'a> {
    workspaces: &'a [Workspace],
    current: Option<&'a Workspace>,
}

impl<'a> WorkspaceContext<'a> {
    pub fn from_directory(workspaces: &'a [Workspace], cwd: Option<&Path>) -> Self {
        Self {
            workspaces,
            current: cwd.and_then(|cwd| Workspace::innermost(workspaces, cwd)),
        }
    }

    /// Lists must already be daemon-filtered for scope: this selects context,
    /// and authorization remains with the daemon.
    pub fn resolve(
        &self,
        explicit: Option<&SpaceSelector>,
        scoping: Scoping,
        order: ScopeOrder,
    ) -> Option<&'a Workspace> {
        if let Some(selector) = explicit {
            return (self.workspaces.iter())
                .find(|workspace| selector.selects(&workspace.id, workspace.number));
        }
        let scoped = scoping == Scoping::Scoped;
        let scope = || scoped.then(|| self.workspaces.first()).flatten();
        match order {
            ScopeOrder::BeforeDirectory if scoped => scope(),
            ScopeOrder::BeforeDirectory => self.current,
            ScopeOrder::AfterDirectory => self.current.or_else(scope),
        }
    }
}

#[cfg(test)]
mod tests;
