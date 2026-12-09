//! Which spaces read the worktrees of others: a relation between two spaces
//! of one machine, which gives the reader's agent tool the worktree as a
//! readable directory. See `docs/design/spaces.md#readers`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    fsutil::off_runtime,
    model::{ReadWorktree, Reads, SpaceRef, Workspace},
    scope::Caller,
};

pub mod records;

impl Spaces {
    /// Make `reader` a reader of the worktree of each of `targets`, and
    /// return every worktree it reads then. Refuses the reader itself, and a
    /// target without a worktree here that agents may read.
    pub async fn read(
        &self,
        daemon: &dyn Daemon,
        reader: &SpaceId,
        targets: &[SpaceSelector],
    ) -> Result<Vec<ReadWorktree>> {
        let mut read = Vec::new();
        for target in targets {
            let workspace = self.readable_worktree(daemon, target).await?;
            ensure!(
                workspace.id != *reader,
                "a space reads its own worktree already"
            );
            read.push(workspace.id);
        }
        let reader = reader.to_owned();
        self.store
            .write(move |tx| {
                for id in &read {
                    // A removal or conversion may have reserved it since.
                    crate::store::require_ready(tx, id)?;
                    records::record(tx, &reader, id)?;
                }
                records::of(tx, &reader)
            })
            .await
    }

    /// Refuses before a start records anything unless `caller`'s scope
    /// reaches each of `targets` and each has a worktree here to read.
    /// Returns them by ID, which the start grants, so a number another
    /// space takes meanwhile grants nothing the check did not reach.
    pub async fn check_reads(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        targets: &[SpaceSelector],
    ) -> Result<Vec<SpaceSelector>> {
        let coordination = daemon.coordination();
        let mut checked = Vec::new();
        for target in targets {
            let coordination_daemon = daemon.coordination_daemon();
            let reached =
                coordination.reached_space(coordination_daemon, caller, target, Question::Control);
            let id = SpaceSelector::id(&reached.await?);
            self.readable_worktree(daemon, &id).await?;
            checked.push(id);
        }
        Ok(checked)
    }

    /// Make the space a start just recorded, `reader`, a reader of each of
    /// `targets`, which the start checked, and return what it reads then,
    /// unless it read none of them. A target removed or reserved since is
    /// left out with a warning instead of failing the recorded start, as its
    /// removal a moment later would end the reading and keep the reader.
    pub async fn read_for_start(
        &self,
        daemon: &dyn Daemon,
        reader: &SpaceId,
        targets: &[SpaceSelector],
    ) -> (Option<Vec<ReadWorktree>>, Vec<String>) {
        let (mut read, mut warnings) = (None, Vec::new());
        for target in targets {
            match self
                .read(daemon, reader, std::slice::from_ref(target))
                .await
            {
                Ok(now) => read = Some(now),
                Err(error) => warnings.push(format!(
                    "the space does not read the worktree of {target}: {error:#}"
                )),
            }
        }
        (read, warnings)
    }

    /// End `reader`'s reading of the worktree of each of `targets`, and
    /// return the worktrees it still reads. Refuses a target it does not
    /// read, before it ends any, naming it as given: the caller may reach
    /// the reader but not the target, so the refusal tells nothing of a
    /// space the reader does not read.
    pub async fn unread(
        &self,
        reader: &SpaceId,
        targets: &[SpaceSelector],
    ) -> Result<Vec<ReadWorktree>> {
        let mut named = Vec::new();
        for target in targets {
            let id = self.space(target).await.ok().map(|space| space.id);
            named.push((target.to_string(), id));
        }
        let reader = reader.to_owned();
        self.store
            .write(move |tx| {
                let read = records::read_ids(tx, &reader)?;
                let unread = |id: &Option<SpaceId>| id.as_ref().is_none_or(|id| !read.contains(id));
                if let Some((target, _)) = named.iter().find(|(_, id)| unread(id)) {
                    anyhow::bail!("this space does not read the worktree of space {target}");
                }
                for id in named.iter().filter_map(|(_, id)| id.as_ref()) {
                    records::forget(tx, &reader, id)?;
                }
                records::of(tx, &reader)
            })
            .await
    }

    /// The space `reader` as a reply to a change of what it reads shows it.
    pub async fn reads_of(&self, reader: &SpaceId) -> Result<Reads> {
        let reader = Box::new(self.space_by_id(reader).await?);
        Ok(Reads { reader })
    }

    /// The spaces that read the worktree of the workspace `read`, by name.
    pub async fn readers(&self, read: &SpaceId) -> Result<Vec<SpaceRef>> {
        let read = read.to_owned();
        self.store.read(move |db| records::readers(db, &read)).await
    }

    /// The spaces whose worktrees `reader` reads.
    pub async fn read_spaces(&self, reader: &SpaceId) -> Result<Vec<SpaceId>> {
        let reader = reader.to_owned();
        self.store
            .read(move |db| records::read_ids(db, &reader))
            .await
    }

    /// The workspace `selector` names, once its worktree is ready, there and
    /// verified as its own, so an agent may work in it or read it.
    pub async fn readable_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        ensure!(
            workspace.state == crate::state::WorkspaceState::Ready,
            "workspace {} is {}, and only a ready worktree is read",
            workspace.name,
            workspace.state
        );
        let path = &workspace.path;
        ensure!(
            self.file_access
                .checked(&self.notifications, path, off_runtime::is_dir(path))
                .await?,
            "the worktree of workspace {} is missing at {}",
            workspace.name,
            path.display()
        );
        self.file_access
            .checked(
                &self.notifications,
                path,
                self.verify_worktree(daemon, &workspace),
            )
            .await?;
        Ok(workspace)
    }
}

#[cfg(test)]
mod tests;
