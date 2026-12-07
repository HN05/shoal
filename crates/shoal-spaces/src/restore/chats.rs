//! A restored chat's place: where it ran, which it does not own, and where
//! its restore records it again under its ID, stopped.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result, ensure};
use std::path::PathBuf;

use crate::model::{KeptChat, RemovedSpace, Space, SpaceRepository, Workdir};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

impl Spaces {
    /// Stopped, in the place it ran, with its mode and permissions. Its
    /// restore puts back its links and what it saved of its agent.
    pub(super) async fn reopen_chat_place(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        parent: Option<SpaceId>,
    ) -> Result<()> {
        let kept = (removed.chat()).context("the removal record is not a chat's")?;
        let repository = (removed.repository_id.clone()).map(crate::repository::Selector::from);
        let root_dir = kept_root_dir(removed, kept)?;
        let workplace = (self.reserve_workplace(daemon, repository, root_dir)).await?;
        let chat = restored_record(removed, kept, workplace.workdir()?);
        (self.record_in_workplace(daemon, chat, workplace, parent, None, None)).await?;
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
