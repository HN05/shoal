//! Launches: starting an agent as a [`Launch`] asks, for a client such as
//! `shoal start` or for the daemon itself. See `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::protocol::{LaunchAnswer, Launched};
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;

use crate::scope::Caller;
use shoal_core::launches;

mod admission;
mod blockers;
pub mod check;
pub mod create;
mod destination;
pub mod elsewhere;
pub mod entering;
mod home;
pub mod labels;
mod launchable;
mod origins;
pub mod placement;
pub use placement::lifetime;
mod pooling;
pub mod repository;
mod review;
mod run;
mod settle;
pub mod setup;
mod shape;
pub mod source;
pub mod space;
mod state;
pub mod worker;
pub mod workspace;

impl Spaces {
    pub async fn launch(
        &self,
        daemon: &Arc<dyn Daemon>,
        launch: Launch,
        source: LaunchSource,
        caller: &Caller,
    ) -> Result<LaunchAnswer> {
        if !review::starts_reviewer(&launch) {
            return self.launch_given(daemon, launch, source, caller).await;
        }
        let (reviewer, review) = self.reviewer_launch(&**daemon, launch, caller).await?;
        let launched = (self.launch_given(daemon, reviewer, source, Caller::root())).await;
        if launched.is_err() {
            // No agent writes the review its start asked for.
            self.drop_reviewer_request(&**daemon, review).await;
        }
        launched
    }

    /// [`Self::launch`] of `launch`, which starts no new reviewer.
    async fn launch_given(
        &self,
        daemon: &Arc<dyn Daemon>,
        mut launch: Launch,
        source: LaunchSource,
        caller: &Caller,
    ) -> Result<LaunchAnswer> {
        self.launch_given_spaces(&**daemon, &mut launch, caller)
            .await?;
        let placement = match self
            .launch_where_placed(&**daemon, &mut launch, &source, caller)
            .await?
        {
            placement::Placed::Elsewhere(launched) => {
                return Ok(LaunchAnswer::Launched(Box::new(launched)));
            }
            placement::Placed::Pooled(pooled) => return Ok(LaunchAnswer::Pooled(pooled)),
            placement::Placed::Here(here) => here,
        };
        let forwarded = launch.forwarded.is_some();
        let held = carried_commits(&launch);
        let mut launched =
            (self.launch_here(daemon, launch, source, caller).await).map(|mut launched| {
                placement.report(&mut launched);
                launched
            });
        if let Ok(launched) = &mut launched {
            (self.add_tree_elsewhere(&**daemon, &mut launched.space)).await;
        }
        // A pending worktree that starts from them keeps them from here.
        if let Some((origin, commits)) = &held {
            for commit in commits {
                self.release_carried_hold(&**daemon, (origin, commit)).await;
            }
        }
        // The machine that forwarded it finds the space through the hub once
        // it hears of it.
        if forwarded && let Ok(launched) = &launched {
            daemon.hub().listed(&launched.space.id).await;
        }
        if let Ok(launched) = &mut launched {
            answer_kept_number(&**daemon, launched).await;
        }
        launched.map(|launched| LaunchAnswer::Launched(Box::new(launched)))
    }

    async fn launch_here(
        &self,
        daemon: &Arc<dyn Daemon>,
        mut launch: Launch,
        source: LaunchSource,
        caller: &Caller,
    ) -> Result<Launched> {
        self.take_carried(&**daemon, &mut launch).await?;
        launches::ensure_copy_fits(&launch)?;
        launches::ensure_in_fits(&launch)?;
        self.select_launch_spaces(&**daemon, &mut launch).await?;
        self.take_parent_repository(&**daemon, &mut launch, caller)
            .await?;
        self.settle_launch_run(&**daemon, &mut launch, caller)
            .await?;
        let run = launches::run::settled_run(&launch).cloned();
        let shape = self.launch_shape(&**daemon, &launch, caller).await?;
        launches::ensure_fits(&launch, (shape.worktree, shape.branch), Some(&shape.mode))?;
        (self.ensure_machine_admits(&**daemon, &launch, &shape, caller)).await?;
        self.authorize_setup(&**daemon, &launch, caller).await?;
        let manual = source == LaunchSource::Manual;
        let mut launched = match shape.starts_worker(&launch) {
            true => {
                self.launch_worker(&**daemon, launch, shape, source, caller)
                    .await
            }
            false => {
                self.launch_space(daemon, launch, shape, source, caller)
                    .await
            }
        }?;
        let started = (&launched.space.id, &mut launched.warnings);
        (self.link_launch_run(&**daemon, run, started, caller)).await;
        if manual && launched.entry.is_some() {
            self.record_launch_interaction(&**daemon, &launched, caller)
                .await;
        }
        Ok(launched)
    }

    /// Only the user's own start, made by hand, counts. A scoped caller's
    /// start is not theirs.
    async fn record_launch_interaction(
        &self,
        daemon: &dyn Daemon,
        launched: &Launched,
        caller: &Caller,
    ) {
        let space = SpaceSelector::id(&launched.space.id);
        daemon
            .agents()
            .record_user_interaction(caller, &space)
            .await;
    }

    /// The space it goes below, here or on another joined machine, by ID.
    /// A bare `--in` stays bare for settling, which resolves it within the
    /// caller's scope.
    pub async fn select_launch_spaces(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
    ) -> Result<()> {
        if let Some(parent) = &launch.parent {
            launch.parent = Some(SpaceSelector::Id(self.parent_id(daemon, parent).await?));
        }
        Ok(())
    }
}

/// For a launch another joined machine forwarded: the URL of the origin it
/// carried commits of, with those commits, each once, which this machine
/// holds until the launch ends. They are its base's and the one that keeps a
/// copy's files.
pub fn carried_commits(launch: &Launch) -> Option<(String, Vec<shoal_refs::CommitId>)> {
    let carried = launch.forwarded.as_ref()?;
    let origin = carried.origin.clone()?;
    let base = carried.commit.clone();
    // A copy without unsaved files carried them as its base, held once.
    let files = (launch.carried_copy.as_ref()).map(|copy| copy.files.clone());
    let files = files.filter(|files| base.as_ref() != Some(files));
    Some((origin, base.into_iter().chain(files).collect()))
}

/// Answers with the number the space of `launched` keeps across the
/// network, so a selector copied from the answer names it. A failed read
/// leaves the one it took here, since the start has happened.
async fn answer_kept_number(daemon: &dyn Daemon, launched: &mut Launched) {
    let space = &mut launched.space;
    match daemon.hub().kept_number(&space.id, space.number).await {
        Ok(number) => space.number = number,
        Err(error) => crate::log!("could not read the number {} keeps: {error:#}", space.name),
    }
}

#[cfg(test)]
mod tests;
