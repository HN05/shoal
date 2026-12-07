//! A restored space's record, opened again under its ID, stopped: with its
//! worktree where it had one, else where it ran.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result, ensure};
use std::path::PathBuf;

use crate::model::{KeptChat, RemovedSpace, Space, SpaceRepository, Workdir};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

impl Spaces {
    /// Below `parent`. A space that had a worktree gets it back through the
    /// worktree step, which records the space with it.
    pub(super) async fn reopen_record(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        parent: Option<SpaceId>,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        match removed.workspace() {
            Some(_) => (self.reopen_worktree(daemon, removed, parent, warnings)).await,
            None => self.reopen_in_workplace(daemon, removed, parent).await,
        }
    }

    /// In the place it ran, with its mode and permissions.
    async fn reopen_in_workplace(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        parent: Option<SpaceId>,
    ) -> Result<()> {
        let kept = (removed.chat()).context("the removal record keeps no mode")?;
        let repository = (removed.repository_id.clone()).map(crate::repository::Selector::from);
        let root_dir = kept_root_dir(removed, kept)?;
        let workplace = (self.reserve_workplace(daemon, repository, root_dir)).await?;
        let space = restored_record(removed, kept, workplace.workdir()?);
        (self.record_in_workplace(daemon, space, workplace, parent, None, None)).await?;
        Ok(())
    }
}

/// The `root_dir` a space without a repository ran in, refused once that
/// no longer exists; none for a space with a repository.
fn kept_root_dir(removed: &RemovedSpace, kept: &KeptChat) -> Result<Option<PathBuf>> {
    if removed.repository_id.is_some() {
        return Ok(None);
    }
    let root_dir = (kept.root_dir.clone())
        .with_context(|| format!("{} recorded no root_dir it ran in", removed.name))?;
    ensure!(
        root_dir.is_dir(),
        "{} ran in {}, which no longer exists",
        removed.name,
        root_dir.display()
    );
    Ok(Some(root_dir))
}

/// Under its ID, stopped, with what it was given, working in `workdir`.
fn restored_record(removed: &RemovedSpace, kept: &KeptChat, workdir: Workdir) -> Space {
    Space {
        id: removed.space_id.clone(),
        number: Default::default(),
        repository: (removed.repository_id.clone()).map(SpaceRepository::without_worktree),
        name: removed.name.clone(),
        mode: Some(kept.mode.clone()),
        narrowing: kept.narrowing,
        links: Default::default(),
        review: Vec::new(),
        holds: Vec::new(),
        agent_state: None,
        progress: None,
        sleep: None,
        wake_at: None,
        asleep: None,
        restart: None,
        parent: None,
        children: Vec::new(),
        reads: Vec::new(),
        workdir,
        // Its agent is the one the saved agents its restore puts back
        // name.
        agent: None,
        started_at: crate::time::UnixTime::now(),
        tmp_dir: None,
        completion: None,
        // A disposable space keeps no removal record to restore.
        disposable: false,
        hidden: false,
        instead: Default::default(),
        coordinator_state: None,
        space_state: SpaceState::of(&SpaceSnapshot::chat()),
    }
}
