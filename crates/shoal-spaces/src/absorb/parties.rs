//! Who an absorb involves and what becomes of the absorbed space's code,
//! each refused before anything changes.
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
    /// The target is not done, and the request forces the absorb.
    pub(super) forced: bool,
    /// The user holds the target and the caller may release the hold.
    pub(super) release_holds: bool,
}

pub(super) enum Code {
    None,
    Merge {
        target: Box<Workspace>,
        into: Box<Workspace>,
    },
    /// It has nowhere to go and is left behind, which its removal keeps.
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

    /// Read before the work moves: the target's files, which moved or its
    /// checkpoint keeps, the commits of a detached HEAD, which a forced
    /// absorb leaves behind. The spaces below it move up, so none goes with
    /// it.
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

    /// No removal, stop or other lifecycle operation runs in the target
    /// meanwhile.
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

    /// A forced absorb takes the target as it is.
    pub(super) async fn stop_absorbed(&self, daemon: &dyn Daemon, parties: &Parties) -> Result<()> {
        let selector = SpaceSelector::id(&parties.target.id);
        (daemon
            .agents()
            .stop_space_manually(&selector, false, QueuedLaunches::Cancel))
        .await?;
        Ok(())
    }

    /// The one `into` names, else the caller's own, else, for the user, the
    /// target's parent.
    async fn absorber(
        &self,
        target: &Space,
        into: Option<&SpaceSelector>,
        caller: &Caller,
    ) -> Result<Space> {
        // Space 0, the root, takes no work.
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

    /// Refuses absorbing the target into itself or a space below it, which
    /// the absorb removes or moves.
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

    /// Refuses while another lifecycle operation, such as a stop or a
    /// removal, runs in either workspace.
    async fn ensure_settled(&self, target: &Space, into: &Space) -> Result<()> {
        for space in [target, into] {
            if space.worktree().is_some() {
                self.check_lifecycle(&space.id).await?;
            }
        }
        Ok(())
    }

    /// Forced when the target is not done, which only `force` absorbs.
    async fn ensure_done(&self, target: &Space, force: bool) -> Result<bool> {
        if self.done_at_head(target).await? {
            return Ok(false);
        }
        shoal_protocol::target_checks::lifecycle::absorb_done(target, false, force)?;
        Ok(true)
    }

    /// For a workspace, the completion must be at its current HEAD.
    async fn done_at_head(&self, space: &Space) -> Result<bool> {
        let Some(completion) = self.completion(&space.id).await? else {
            return Ok(false);
        };
        Ok(match space.to_workspace() {
            Some(workspace) => current_head(&workspace).await? == completion.head,
            None => true,
        })
    }

    /// A workspace's branch merges into that of a workspace of its
    /// repository. Code with nowhere else to go is refused unless `force`
    /// leaves it behind.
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
        // A detached HEAD on either side leaves no branch to merge.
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
            "{} has commits the default branch lacks or uncommitted files, and no branch of {} in its repository takes them; make it a workspace with shoal convert workspace first, or pass --force to leave the code behind",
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

    /// A scoped `caller` may release only as its `user_holds` permission
    /// allows, asked before anything moves.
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
