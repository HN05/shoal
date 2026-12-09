//! The spaces a start copies, starts in or forks from, which it settles
//! before anything that reads settings: its repository and settings follow
//! from them. A bare flag names the space the start was made in, else the
//! caller picks one.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::launches::{Launch, SpaceChoice, settling::SpacePurpose};

use super::{repository::names_repository, step::Step};
use crate::scope::Caller;
use fork::{ForkSource, fork_source};
use made_in::{MadeIn, copy_source, made_in_space};

mod fork;
mod made_in;

impl Spaces {
    /// Refuses together the spaces outside `caller`'s scope that the start
    /// names to run in, to copy, to go below and to fork from, so that its
    /// command asks to reach them all at once. Any other refusal waits for
    /// the step that settles its space.
    pub async fn refuse_named_outsiders(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<()> {
        let in_workspace = launch.in_workspace.as_ref();
        let fork_from = launch.fork_from.as_ref();
        let mut checks = vec![
            named_space_reached(daemon, in_workspace, caller, Question::Control).await,
            self.named_copy_reached(daemon, launch, caller).await,
            named_parent_reached(daemon, launch, caller).await,
            named_space_reached(daemon, fork_from, caller, Question::Control).await,
        ];
        // The new space reads only spaces the caller reads.
        for read in &launch.reads {
            let read = SpaceChoice::Space(read.clone());
            checks.push(named_space_reached(daemon, Some(&read), caller, Question::Read).await);
        }
        OutsideReach::together(checks.into_iter().map(outside_only))
    }

    /// Refuses the workspace the start names to copy unless `caller`'s scope
    /// reaches it, as the copy confines it: a chat sees the workspace it runs
    /// in, which its scope may not reach.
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
        let coordination = daemon.coordination();
        let source = &mut copied.creation.source;
        (coordination.copy_within(daemon.coordination_daemon(), caller, source)).await
    }

    /// Puts the spaces in `launch` by name, with the session and agent a
    /// fork starts from and the space it goes below. `picks` says whether
    /// the caller picks a space the start's directory does not give.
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
            let made_in = self.made_in(daemon, launch, purpose, caller).await?;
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
        self.settle_fork(daemon, launch, picks, caller).await
    }

    /// The space a start was made in, which a bare flag for `purpose`
    /// names, among those the caller's scope reaches.
    async fn made_in(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        purpose: SpacePurpose,
        caller: &Caller,
    ) -> Result<Option<SpaceId>> {
        let coordination = daemon.coordination();
        let visible =
            (coordination.visible_spaces(daemon.coordination_daemon(), caller, Question::Control))
                .await?;
        // A chat sees the workspace it is hosted in, which its scope does
        // not reach, so it starts in, copies and forks none of it.
        let reached =
            (coordination.reached_spaces(daemon.coordination_daemon(), caller, Question::Control))
                .await?;
        let spaces: Vec<_> = (visible.into_iter())
            .filter(|space| {
                reached
                    .as_ref()
                    .is_none_or(|reached| reached.contains(&space.id))
            })
            .map(|space| {
                let id = space.id.clone();
                let worktree = space
                    .into_workspace()
                    .ok()
                    .map(|workspace| workspace.path.clone());
                (id, worktree)
            })
            .collect();
        let root = match &launch.directory {
            Some(directory) => shoal_git::containing_worktree(directory).await,
            None => None,
        };
        let made_in = MadeIn {
            spaces: &spaces,
            root: root.as_deref(),
            own: &caller.space_id,
        };
        Ok(made_in.space_for(purpose))
    }

    /// A copy goes into the copied workspace's repository unless the launch
    /// names one, as a number does beside a branch or issue, so its modes
    /// and settings are that repository's.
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

    /// As a launch settles them, which nobody answers, refusing what the
    /// start's directory does not give.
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

    /// A fork that goes below the space it forks from names that space as
    /// its parent, and takes its agent unless it names one.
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
                let made_in = (self.made_in(daemon, launch, SpacePurpose::Fork, caller)).await?;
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

/// `result`'s refusal of spaces outside the scope, and nothing of any other.
fn outside_only(result: Result<()>) -> Result<()> {
    match result {
        Err(error) if error.is::<OutsideReach>() => Err(error),
        _ => Ok(()),
    }
}

/// Refuses the space the start names to go below unless `caller`'s scope
/// reaches it.
async fn named_parent_reached(daemon: &dyn Daemon, launch: &Launch, caller: &Caller) -> Result<()> {
    if launch.parent.is_none() {
        return Ok(());
    }
    let mut parent = launch.parent.clone();
    let coordination = daemon.coordination();
    (coordination.parent_below(daemon.coordination_daemon(), caller, &mut parent)).await
}

/// Refuses the space `choice` names unless `caller` answers yes to
/// `question` for it; a bare flag names one the start was made in.
async fn named_space_reached(
    daemon: &dyn Daemon,
    choice: Option<&SpaceChoice>,
    caller: &Caller,
    question: Question,
) -> Result<()> {
    let Some(named) = choice.and_then(SpaceChoice::named) else {
        return Ok(());
    };
    let coordination = daemon.coordination();
    let reached = coordination.reached_space(daemon.coordination_daemon(), caller, named, question);
    reached.await.map(drop)
}
