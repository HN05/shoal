use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Requester;
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::workspace_heads::current_head;

use super::{code::Folded, records::TakenOver};
use crate::{
    git::{self, default_branch::DefaultBranchLookup},
    model::{Space, SpaceRef, Workspace},
    protocol::QueuedLaunches,
    removal::UnsavedWork,
    scope::Caller,
    state::WorkspaceState,
};
use shoal_protocol::{
    absorb::{Absorb, Absorbed},
    space_names::SpaceSelector,
};

pub(super) struct Parties {
    pub(super) target: Space,
    pub(super) into: Space,
    pub(super) code: Code,
    pub(super) forced: bool,
    pub(super) release_holds: bool,
}

pub(super) enum Code {
    None,
    Merge {
        target: Box<Workspace>,
        into: Box<Workspace>,
    },
    Discard,
}

impl Parties {
    pub(super) fn absorbed(
        &self,
        folded: Folded,
        children: Vec<SpaceRef>,
        taken: TakenOver,
    ) -> Absorbed {
        Absorbed {
            space: self.target.space_ref(),
            into: self.into.space_ref(),
            merge: folded.merge,
            carried: folded.carried,
            discarded: matches!(self.code, Code::Discard),
            links: taken.links,
            files: taken.files,
            threads: taken.threads,
            children,
            withdrawn: taken.withdrawn,
            warnings: taken.warnings,
        }
    }
}

impl Spaces {
    /// The caller's scope already confined the target to below its own space
    /// and the space that takes it to one it reaches.
    pub(super) async fn absorb_parties(
        &self,
        daemon: &dyn Daemon,
        request: &Absorb,
        caller: &Caller,
    ) -> Result<Parties> {
        let target = self.space(&request.space).await?;
        let into = self
            .absorber(&target, request.into.as_ref(), caller)
            .await?;
        self.ensure_outside(&target, &into).await?;
        shoal_protocol::target_checks::LifecycleEvent::Receive
            .judge(&into)
            .require()?;
        let forced = self.ensure_done(&target, request.force).await?;
        self.ensure_settled(&target, &into).await?;
        let code = self.code_of(daemon, &target, &into, request.force).await?;
        let release_holds = self.absorb_holds(daemon, &target, caller).await?;
        Ok(Parties {
            target,
            into,
            code,
            forced,
            release_holds,
        })
    }

    /// Reads before the work moves, since the spaces below the target move up
    /// and none goes with it.
    pub(super) async fn removal_consent(&self, parties: &Parties) -> Result<UnsavedWork> {
        let detached_head = match parties.target.to_workspace() {
            Some(target) if target.branch().is_none() => Some(current_head(&target).await?),
            _ => None,
        };
        Ok(UnsavedWork::Confirmed {
            files: true,
            detached_head,
            files_restorable: true,
            children: Some(Vec::new()),
        })
    }

    pub(super) async fn while_target_reserved<T>(
        &self,
        parties: &Parties,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let source = parties.target.clone();
        let into = parties.into.id.clone();
        let forced = parties.forced;
        let check = move |db: &shoal_store::Read<'_>| {
            let state = db.state();
            let done = crate::spaces::done::recorded(state, &source.id).is_some();
            shoal_protocol::target_checks::lifecycle::absorb_done(&source, done, forced)?;
            for id in [&source.id, &into] {
                ensure!(
                    shoal_store::spaces::exists(state, id),
                    "space {id} was removed meanwhile"
                );
                if let Some(row) = shoal_store::spaces::workspace_row(state, id) {
                    ensure!(
                        shoal_protocol::target_checks::lifecycle::reservable(row.state, false),
                        "workspace {id} is {}",
                        row.state
                    );
                }
            }
            Ok(())
        };
        let Some(target) = parties.target.to_workspace() else {
            self.store.read(check).await?;
            return work.await;
        };
        let reserved = self
            .reserve_checked(
                &target.id,
                WorkspaceState::Updating,
                Default::default(),
                check,
            )
            .await?;
        let done = work.await;
        (self.release_lifecycle(reserved, target.error.clone())).await?;
        done
    }

    pub(super) async fn stop_absorbed(&self, daemon: &dyn Daemon, parties: &Parties) -> Result<()> {
        let selector = SpaceSelector::id(&parties.target.id);
        (daemon
            .agents()
            .stop_space_manually(&selector, false, QueuedLaunches::Cancel))
        .await?;
        Ok(())
    }

    async fn absorber(
        &self,
        target: &Space,
        into: Option<&SpaceSelector>,
        caller: &Caller,
    ) -> Result<Space> {
        match (into, caller.space_id.clone().unless_root()) {
            (Some(into), _) => self.space(into).await,
            (None, Some(own)) => self.space(&SpaceSelector::id(&own)).await,
            (None, None) => {
                let parent = target
                    .parent
                    .as_ref()
                    .context("the space's parent is unavailable")?;
                ensure!(
                    !parent.id.is_root(),
                    "{} is a top-level space; name the space that takes its work with --into",
                    target.label()
                );
                self.space(&SpaceSelector::id(&parent.id)).await
            }
        }
    }

    async fn ensure_outside(&self, target: &Space, into: &Space) -> Result<()> {
        let inside = self.within_subtree(&target.id, &into.id).await?;
        ensure!(
            !inside,
            "{} is {} or below it, which absorbing it removes or moves; name another space with --into",
            into.label(),
            target.label()
        );
        Ok(())
    }

    async fn ensure_settled(&self, target: &Space, into: &Space) -> Result<()> {
        for space in [target, into] {
            if space.worktree().is_some() {
                self.check_lifecycle(&space.id).await?;
            }
        }
        Ok(())
    }

    async fn ensure_done(&self, target: &Space, force: bool) -> Result<bool> {
        if self.done_at_head(target).await? {
            return Ok(false);
        }
        shoal_protocol::target_checks::lifecycle::absorb_done(target, false, force)?;
        Ok(true)
    }

    async fn code_of(
        &self,
        daemon: &dyn Daemon,
        target: &Space,
        into: &Space,
        force: bool,
    ) -> Result<Code> {
        let Some(target) = target.to_workspace() else {
            return Ok(Code::None);
        };
        self.verify_worktree(daemon, &target).await?;
        let takes_branch = |into: &Workspace| {
            into.repository_id() == target.repository_id()
                && into.branch().is_some()
                && target.branch().is_some()
        };
        if let Some(into) = into.to_workspace().filter(takes_branch) {
            self.verify_worktree(daemon, &into).await?;
            let (target, into) = (Box::new(target), Box::new(into));
            return Ok(Code::Merge { target, into });
        }
        if !self.has_code(daemon, &target).await? {
            return Ok(Code::None);
        }
        ensure!(
            force,
            "{} has commits the default branch lacks or uncommitted files, and no branch of {} in its repository takes them; give it a worktree with shoal worktree add first, or pass --force to leave the code behind",
            target.name,
            into.label()
        );
        Ok(Code::Discard)
    }

    async fn has_code(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<bool> {
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let default = git::default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await?;
        let path = &workspace.path;
        let commits = git::status::commits_between(path, &git::local_ref(&default), "HEAD").await?;
        Ok(commits > 0 || !git::status::porcelain(path).await?.is_empty())
    }

    async fn absorb_holds(
        &self,
        daemon: &dyn Daemon,
        target: &Space,
        caller: &Caller,
    ) -> Result<bool> {
        if caller.removes_over_holds() {
            return Ok(true);
        }
        if !self.user_holds(&target.id) {
            return Ok(false);
        }
        daemon
            .coordination()
            .authorize_taking_holds(daemon.coordination_daemon(), caller, target, true)
            .await?;
        Ok(true)
    }
}
