//! The spaces a start copies, starts in or forks from are settled before
//! anything that reads settings, since the start's repository and settings
//! follow from them.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::launches::{Launch, SpaceChoice, settling::SpacePurpose};
use shoal_protocol::repository::OriginKey;

use super::{repository::names_repository, step::Step};
use crate::model::Access;
use crate::replicas::{Elsewhere, Whereabouts};
use crate::scope::Caller;
use fork::{ForkSource, fork_source};
use made_in::{MadeIn, copy_source, made_in_space};

mod fork;
mod made_in;

/// A worktree elsewhere whose repository this machine has not registered.
pub(in crate::launches) struct UnregisteredWorktree {
    elsewhere: Elsewhere,
    origin: String,
}

impl Spaces {
    /// Refuses them together, so that its command asks to reach them all at
    /// once. Any other refusal waits for the step that settles its space.
    pub async fn refuse_named_outsiders(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<()> {
        let in_workspace = launch.in_workspace.as_ref();
        let fork_from = launch.fork_from.as_ref();
        let mut checks = vec![
            named_space_reached(daemon, in_workspace, caller, Need::Control).await,
            self.named_copy_reached(daemon, launch, caller).await,
            named_parent_reached(daemon, launch, caller).await,
            named_space_reached(daemon, fork_from, caller, Need::Control).await,
        ];
        // The new space reads only spaces the caller reads.
        for read in &launch.reads {
            let read = SpaceChoice::Space(read.clone());
            checks.push(
                named_space_reached(daemon, Some(&read), caller, Need::Read(Reading::Only)).await,
            );
        }
        for worktree in &launch.read_worktrees {
            checks.push((self.check_home_access(daemon, caller, worktree, Access::Read)).await);
        }
        if let Some(worktree) = &launch.write {
            checks.push(self.check_writes(daemon, caller, worktree).await);
        }
        OutsideReach::together(checks.into_iter().map(outside_only))
    }

    /// A chat sees the workspace it runs in, which its scope may not reach.
    async fn named_copy_reached(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<()> {
        if launch.copy.as_ref().and_then(SpaceChoice::named).is_none() {
            return Ok(());
        }
        let Some(mut copied) = self.launch_copy(daemon, launch, caller).await? else {
            return Ok(());
        };
        (self.copy_within(daemon, caller, &mut copied.creation.source)).await
    }

    pub(super) async fn settle_given_spaces(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        picks: bool,
        caller: &Caller,
    ) -> Result<Step<()>> {
        for purpose in [SpacePurpose::Copy, SpacePurpose::In] {
            let given = match purpose {
                SpacePurpose::Copy => copy_source(launch),
                _ => launch.in_workspace.clone(),
            };
            if given != Some(SpaceChoice::Current) {
                continue;
            }
            let made_in = self.made_in(daemon, purpose, caller).await?;
            let space = match made_in_space(made_in, purpose, picks)? {
                Step::Settled(space) => space,
                Step::Open(open) => return Ok(Step::Open(open)),
            };
            match purpose {
                SpacePurpose::Copy => launch.copy = Some(SpaceChoice::Space(space)),
                _ => launch.in_workspace = Some(SpaceChoice::Space(space)),
            }
        }
        self.take_copied_repository(daemon, launch, caller).await?;
        self.take_written_repository(daemon, launch, caller).await?;
        self.settle_fork(daemon, launch, picks, caller).await
    }

    async fn made_in(
        &self,
        daemon: &dyn Daemon,
        purpose: SpacePurpose,
        caller: &Caller,
    ) -> Result<Option<SpaceId>> {
        let coordination = daemon.coordination();
        let visible = (coordination.visible_spaces(
            daemon.coordination_daemon(),
            caller,
            Need::ReadControlled(Reading::Only),
        ))
        .await?;
        // A chat sees the workspace it is hosted in, which its scope does
        // not reach, so it starts in, copies and forks none of it.
        let reach =
            (coordination.reach(daemon.coordination_daemon(), caller, Need::Control)).await?;
        let spaces: Vec<_> = (visible.into_iter())
            .filter(|space| reach.takes(&space.id))
            .map(|space| (space.id.clone(), space.worktree().is_some()))
            .collect();
        let made_in = MadeIn {
            spaces: &spaces,
            own: &caller.space_id,
        };
        Ok(made_in.space_for(purpose))
    }

    async fn take_copied_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        if names_repository(launch)? {
            return Ok(());
        }
        if let Some(copied) = self.launch_copy(daemon, launch, caller).await? {
            launch.repository = Some(copied.repository.to_string());
        }
        Ok(())
    }

    /// A start that writes a worktree is one in its repository, which this
    /// machine registers for a start that stays here. The access to the
    /// worktree is checked before anything is cloned.
    async fn take_written_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        let Some(written) = self.name_written_repository(daemon, launch).await? else {
            return Ok(());
        };
        if !self.stays_on_caller(daemon, launch, caller).await? {
            return Ok(());
        }
        let home = crate::replicas::joined_machine(daemon, &written.elsewhere.home).await?;
        let from = (&written.elsewhere, &home);
        (self.ensure_home_gives(daemon, caller, from, Access::Write)).await?;
        let repository = (daemon.repositories())
            .register_repository(written.origin.into(), None, None)
            .await?;
        launch.repository = Some(repository.id.to_string());
        Ok(())
    }

    /// Names the repository of the worktree the start writes, and answers
    /// with the worktree while this machine has not registered it.
    pub(in crate::launches) async fn name_written_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
    ) -> Result<Option<UnregisteredWorktree>> {
        let Some(worktree) = &launch.write else {
            return Ok(None);
        };
        if launch.repository.is_some() || launch.forwarded.is_some() {
            return Ok(None);
        }
        let found = self.locate_worktree(daemon, worktree).await?;
        if let Some(row) = shoal_store::spaces::worktree_row(&self.store.state(), found.worktree())
        {
            launch.repository = Some(row.repository_id.to_string());
            return Ok(None);
        }
        let Whereabouts::Elsewhere(elsewhere) = found else {
            bail!("{worktree} went meanwhile");
        };
        let origin = elsewhere.origin.clone().with_context(|| {
            format!("the repository of {worktree} has no origin another machine could clone")
        })?;
        let repositories = daemon.repositories().all().await?;
        let key = OriginKey::of(&origin);
        if let Some(registered) = crate::repository::with_origin(&repositories, &key) {
            launch.repository = Some(registered.id.to_string());
            return Ok(None);
        }
        launch.repository = Some(origin.clone());
        Ok(Some(UnregisteredWorktree { elsewhere, origin }))
    }

    pub(in crate::launches) async fn launch_given_spaces(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        match self
            .settle_given_spaces(daemon, launch, false, caller)
            .await?
        {
            Step::Settled(()) => Ok(()),
            Step::Open(_) => bail!("the launch leaves a space open that only a terminal picks"),
        }
    }

    async fn settle_fork(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        picks: bool,
        caller: &Caller,
    ) -> Result<Step<()>> {
        let Some(choice) = launch.fork_from.clone() else {
            return Ok(Step::Settled(()));
        };
        let (space, keeps_parent) = match fork_source(launch, choice) {
            ForkSource::Named {
                space,
                keeps_parent,
            } => (space, keeps_parent),
            ForkSource::MadeIn { keeps_parent } => {
                let made_in = (self.made_in(daemon, SpacePurpose::Fork, caller)).await?;
                match made_in_space(made_in, SpacePurpose::Fork, picks)? {
                    Step::Settled(space) => (space, keeps_parent),
                    Step::Open(open) => return Ok(Step::Open(open)),
                }
            }
        };
        let forked = daemon.agents().fork_session(&space, caller).await?;
        launch.agent.get_or_insert(forked.agent);
        launch.fork = Some(forked.session);
        launch.fork_from = None;
        if !keeps_parent {
            launch.parent = Some(space);
        }
        Ok(Step::Settled(()))
    }
}

fn outside_only(result: Result<()>) -> Result<()> {
    match result {
        Err(error) if error.is::<OutsideReach>() => Err(error),
        _ => Ok(()),
    }
}

async fn named_parent_reached(daemon: &dyn Daemon, launch: &Launch, caller: &Caller) -> Result<()> {
    if launch.parent.is_none() {
        return Ok(());
    }
    let mut parent = launch.parent.clone();
    let coordination = daemon.coordination();
    (coordination.parent_below(daemon.coordination_daemon(), caller, &mut parent)).await
}

async fn named_space_reached(
    daemon: &dyn Daemon,
    choice: Option<&SpaceChoice>,
    caller: &Caller,
    need: Need,
) -> Result<()> {
    let Some(named) = choice.and_then(SpaceChoice::named) else {
        return Ok(());
    };
    let coordination = daemon.coordination();
    let reached = coordination.reached_space(daemon.coordination_daemon(), caller, named, need);
    reached.await.map(drop)
}
