use shoal_core::paths::StateFiles;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::reach::Question;
use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    client::connection::CommandPaths,
    fsutil::atomic::{Permissions, ReplaceOptions},
    model::{Space, Spaces},
    paths::Paths,
    scoping::Scoping,
};
use shoal_protocol::space_names::SpaceSelector;

pub const ATTACH: &str = "attach";

/// Enough to pass over the current space and removed ones.
const ENTRIES_PER_COMMAND: usize = 8;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    spaces: BTreeMap<String, Vec<SpaceId>>,
    /// The worktrees a shell's `shoal cd` entered and left, latest first.
    #[serde(default)]
    worktrees: Vec<WorktreeId>,
}

impl History {
    /// An unreadable history is empty: it only saves typing a name.
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.recent_workspaces())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Apply `change` under a lock, so concurrent commands keep each other's
    /// entries.
    fn update(paths: &Paths, change: impl FnOnce(&mut Self)) -> Result<()> {
        let path = paths.recent_workspaces();
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("json.lock"))?;
        lock.lock()?;
        let mut history = Self::load(paths);
        change(&mut history);
        history.save(paths)
    }

    fn save(&self, paths: &Paths) -> Result<()> {
        crate::fsutil::atomic::replace_atomically(
            &paths.recent_workspaces(),
            &serde_json::to_vec(self)?,
            ReplaceOptions {
                permissions: Permissions::Temporary,
                sync: false,
            },
        )?;
        Ok(())
    }

    fn record(&mut self, command: &str, space_id: &SpaceId) {
        let ids = self.spaces.entry(command.to_owned()).or_default();
        latest_first(ids, space_id);
    }

    fn record_worktree(&mut self, worktree: &WorktreeId) {
        latest_first(&mut self.worktrees, worktree);
    }

    pub fn previous(
        &self,
        command: &str,
        spaces: &[&SpaceId],
        current: &[&SpaceId],
    ) -> Option<SpaceId> {
        self.spaces
            .get(command)?
            .iter()
            .filter(|id| !current.contains(id))
            .find(|id| spaces.contains(id))
            .cloned()
    }

    /// The worktree `shoal cd` entered or left last among `reached`, other
    /// than `current`.
    pub fn previous_worktree(
        &self,
        reached: &[&WorktreeId],
        current: Option<&WorktreeId>,
    ) -> Option<WorktreeId> {
        (self.worktrees.iter())
            .filter(|id| Some(*id) != current)
            .find(|id| reached.contains(id))
            .cloned()
    }
}

fn latest_first<T: PartialEq + Clone>(entries: &mut Vec<T>, entry: &T) {
    entries.retain(|seen| seen != entry);
    entries.insert(0, entry.clone());
    entries.truncate(ENTRIES_PER_COMMAND);
}

/// The one it leaves first: the workspace the current directory is in, then the
/// space the process belongs to.
pub fn current(
    spaces: &Spaces,
    env: &crate::env::Environment,
    scoping: Scoping,
) -> Result<Vec<SpaceId>> {
    let workspace = crate::workspace_context::of_directory(&spaces.workspaces(), scoping)?
        .map(|workspace| workspace.id.clone());
    Ok(workspace
        .into_iter()
        .chain(crate::env::own_space(env))
        .collect())
}

/// `attach -` then returns to the session, whichever process showed it.
pub async fn record_attach(paths: &CommandPaths, selector: &SpaceSelector) {
    remember(paths, ATTACH, selector, |_| true).await;
}

pub fn record_attach_elsewhere(paths: &CommandPaths, space: &SpaceId) {
    if keeps_history(paths) {
        let _ = History::update(paths, |history| history.record(ATTACH, space));
    }
}

/// Remember that a shell's `shoal cd` left the worktree `left` for
/// `entered`, so `shoal cd -` returns to `left`.
pub fn record_worktree_move(
    paths: &CommandPaths,
    left: Option<&WorktreeId>,
    entered: Option<&WorktreeId>,
) {
    if !keeps_history(paths) {
        return;
    }
    let _ = History::update(paths, |history| {
        for worktree in [left, entered].into_iter().flatten() {
            history.record_worktree(worktree);
        }
    });
}

/// Failing to keep the history never fails the command.
pub async fn remember(
    paths: &CommandPaths,
    command: &str,
    selector: &SpaceSelector,
    accepts: impl Fn(&Space) -> bool,
) {
    if !keeps_history(paths) {
        return;
    }
    let Ok(spaces) = crate::client::spaces::list(paths, Question::Control).await else {
        return;
    };
    let Some(target) = spaces.find(selector).filter(|space| accepts(space)) else {
        return;
    };
    let _ = History::update(paths, |history| history.record(command, &target.id));
}

pub fn keeps_history(paths: &CommandPaths) -> bool {
    !crate::caller::inherits_scope(paths)
}

#[cfg(test)]
mod tests;
