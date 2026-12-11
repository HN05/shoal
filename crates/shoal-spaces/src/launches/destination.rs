//! The machine a start goes to, decided before anything machine-specific is
//! read for it: the facts each rule reads, and [`decide::destination`]
//! over them. `docs/design/hub.md` (Placement) states the rules.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::forge::items::reference::ItemInput;
use shoal_protocol::hub::{Member, directory::Listed};
use shoal_protocol::launches::{Launch, SpaceChoice, StartTarget};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

use crate::scope::{Caller, Requester};
use crate::workspace::base_space::names_space;
use shoal_core::launches;

pub(crate) mod decide;

pub(crate) use decide::{Destination, Machine};
use decide::{Facts, Located};

impl Spaces {
    /// Where `launch` goes. A launch another machine forwarded here, or one
    /// of the hub's pool, starts here.
    pub(in crate::launches) async fn launch_destination(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Destination> {
        // A start another machine sent here, as its facts or routing to the
        // space it names sent it, stays; one that needs its caller's
        // machine came to the wrong one.
        if launch.forwarded.is_some() {
            ensure!(
                !launch.needs_this_machine,
                "the start needs its caller's machine, as --machine or its agent's terminal asks, but the space it names runs on another"
            );
            return Ok(Destination::Fixed(Machine::Here));
        }
        if launch.pooled.is_some() {
            return Ok(Destination::Fixed(Machine::Here));
        }
        // Without other machines, a start can only stay.
        if launch.machine.is_none() && daemon.machines().other_machines().await.is_empty() {
            return Ok(Destination::Fixed(Machine::Here));
        }
        let facts = Facts {
            named: self.named_destination(daemon, launch).await?,
            needs_here: needs_here(launch, caller),
            in_workspace: self.located_in(daemon, launch, caller).await?,
            reopened: self.located_reopen(daemon, launch, caller).await?,
            copied: self.located_copy(daemon, launch, caller).await?,
            reads: self.located_reads(daemon, launch, caller).await?,
        };
        decide::destination(&facts)
    }

    /// Names in `launch` the other machine its facts fix it on, which
    /// settles and checks the rest there. A launch that placement sends
    /// elsewhere stays as it is until it launches.
    pub(in crate::launches) async fn route_to_destination(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        let destination = self.launch_destination(daemon, launch, caller).await?;
        if let Destination::Fixed(Machine::Elsewhere(machine)) = destination {
            fix_on(launch, &machine);
        }
        Ok(())
    }

    /// Whether the start stays on the caller's machine whatever else it
    /// names: it names that machine, needs it, or no other machine could
    /// take it.
    pub(in crate::launches) async fn stays_on_caller(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<bool> {
        if daemon.machines().other_machines().await.is_empty() {
            return Ok(true);
        }
        let named = self.named_destination(daemon, launch).await?;
        Ok(matches!(named, Some(Machine::Here)) || needs_here(launch, caller).is_some())
    }

    /// The machine `--machine` names.
    pub(in crate::launches) async fn named_destination(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
    ) -> Result<Option<Machine>> {
        let Some(named) = &launch.machine else {
            return Ok(None);
        };
        let (machine, own) = daemon.machines().named_machine(named).await?;
        Ok(Some(match own {
            true => Machine::Here,
            false => Machine::Elsewhere(Box::new(machine)),
        }))
    }

    /// The workspace `--in` names, once it names one.
    async fn located_in(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        let Some(SpaceChoice::Space(selector)) = &launch.in_workspace else {
            return Ok(None);
        };
        self.space_located(daemon, selector, &selector.to_string(), caller)
            .await
    }

    /// The workspace `--copy` names: here, on another machine as the hub
    /// lists it, or in the hub's pool. A copy of the caller's own
    /// workspace, or of a checkpoint, is made here.
    async fn located_copy(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        let named = launch.copy.as_ref().and_then(SpaceChoice::named);
        let Some(selector) = named.filter(|_| launch.checkpoint.is_none()) else {
            return Ok(None);
        };
        let shown = selector.to_string();
        if self.held_space_id(selector).await?.is_some() {
            return self.space_located(daemon, selector, &shown, caller).await;
        }
        let Ok(Some((machine, listed))) = daemon.hub().machine_of(selector).await else {
            return Ok(None);
        };
        let reached = (daemon.hub())
            .reaches_elsewhere(caller, &listed.space.id, Question::Control)
            .await?;
        let machine = match listed.space.pooled {
            true => Machine::Pool,
            false => Machine::Elsewhere(Box::new(machine)),
        };
        Ok(Some(Located {
            space: shown,
            machine,
            reached,
        }))
    }

    /// Each workspace `--read` names that runs here or, as the hub lists
    /// it, on another machine.
    async fn located_reads(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Vec<Located>> {
        let mut located = Vec::new();
        for read in &launch.reads {
            let named = read.to_string();
            if let Some(found) = self.space_located(daemon, read, &named, caller).await? {
                located.push(found);
            }
        }
        Ok(located)
    }

    /// Where the space `selector` names runs, `named` so: here, else where
    /// the hub lists it. A hub that cannot be asked lists none.
    async fn space_located(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        named: &str,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        if let Some(id) = self.held_space_id(selector).await? {
            let reached = (daemon.coordination())
                .reaches(daemon.coordination_daemon(), caller, &id, Question::Control)
                .await?;
            return Ok(Some(Located {
                space: named.to_owned(),
                machine: Machine::Here,
                reached,
            }));
        }
        let Ok(Some((machine, listed))) = daemon.hub().machine_of(selector).await else {
            return Ok(None);
        };
        let reached = (daemon
            .hub()
            .reaches_elsewhere(caller, &listed.space.id, Question::Control))
        .await?;
        Ok(Some(Located {
            space: named.to_owned(),
            machine: Machine::Elsewhere(Box::new(machine)),
            reached,
        }))
    }

    /// The workspace the launch would reopen, by the branch it names or its
    /// issue: here, as this machine opens it, else one of another machine
    /// that the caller's view of the hub lists.
    async fn located_reopen(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        // A copy starts a new workspace, which reopens no issue's.
        let copies =
            launch.copy.is_some() || launch.checkpoint.is_some() || launch.carried_copy.is_some();
        let issue = launches::named_issue(launch)
            .ok()
            .flatten()
            .filter(|_| !copies);
        let branch = named_branch(launch);
        if branch.is_none() && issue.is_none() {
            return Ok(None);
        }
        if let Some(here) = self.reopened_here(daemon, launch, caller).await? {
            return Ok(Some(here));
        }
        if self.starts_chat(daemon, launch, caller).await {
            return Ok(None);
        }
        let Some(origin) = self.launch_origin(daemon, launch, caller).await else {
            return Ok(None);
        };
        // A hub that cannot be asked lists no other machine's.
        let Ok(Some(view)) = daemon.hub().hub_view(caller, Question::Control).await else {
            return Ok(None);
        };
        let issue = issue.map(|issue| match issue {
            ItemInput::Number(number) => number,
            ItemInput::Url(item) => item.number().get(),
        });
        let reopens = |listed: &&Listed| reopens(listed, &origin, branch.as_deref(), issue);
        let Some(listed) = view.directory.spaces.iter().find(reopens) else {
            return Ok(None);
        };
        let machine = view.directory.machine(&listed.machine).cloned();
        Ok(machine.map(|machine| Located {
            space: Selector::from(listed.space.number).to_string(),
            machine: Machine::Elsewhere(Box::new(machine)),
            reached: true,
        }))
    }

    /// Whether this machine's modes start the launch as a chat, which
    /// reopens no workspace. A mode only another machine defines does not.
    async fn starts_chat(&self, daemon: &dyn Daemon, launch: &Launch, caller: &Caller) -> bool {
        let mut here = Launch {
            machine: None,
            target: launches::decided_target(launch).ok().flatten(),
            ..launch.clone()
        };
        if self.select_launch_spaces(daemon, &mut here).await.is_err()
            || self
                .settle_launch_run(daemon, &mut here, caller)
                .await
                .is_err()
        {
            return false;
        }
        let shape = self.checked_shape(daemon, &here, caller).await;
        matches!(shape, Ok(Some(shape)) if !shape.worktree)
    }

    /// The one this machine opens, unless its modes start the launch as a
    /// chat. A mode only another machine defines still reopens the
    /// workspace with its branch here. This machine's refusal of the
    /// workspace refuses the start, as it would one that stays. A launch in
    /// a repository this machine has not registered reopens none here.
    async fn reopened_here(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        let mut here = Launch {
            machine: None,
            target: launches::decided_target(launch)?,
            ..launch.clone()
        };
        if self
            .origin_elsewhere(daemon, &here, caller)
            .await?
            .is_some()
            || self.inherits_unregistered(daemon, &here).await?
        {
            return Ok(None);
        }
        self.select_launch_spaces(daemon, &mut here).await?;
        self.settle_launch_run(daemon, &mut here, caller).await?;
        let shape = self.checked_shape(daemon, &here, caller).await;
        if matches!(shape, Ok(Some(shape)) if !shape.worktree) {
            return Ok(None);
        }
        let Some(workspace) = self.opened_workspace(daemon, &here, caller).await? else {
            return Ok(None);
        };
        let reached = (daemon.coordination())
            .reaches(
                daemon.coordination_daemon(),
                caller,
                &workspace.id,
                Question::Control,
            )
            .await?;
        Ok(Some(Located {
            space: Selector::from(workspace.number).to_string(),
            machine: Machine::Here,
            reached,
        }))
    }

    /// The key every machine matches the launch's repository by; none for
    /// one this machine does not find, or without an origin.
    async fn launch_origin(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Option<String> {
        if let Ok(Some(url)) = self.origin_elsewhere(daemon, launch, caller).await {
            return Some(shoal_protocol::repository::url_key(&url));
        }
        let found = self.found_repository(daemon, launch, caller).await.ok()??;
        let url = shoal_git::origins().source_url(&found.source).await;
        Some(shoal_protocol::repository::url_key(&url.ok()??))
    }
}

/// Whether another machine's `listed` space is the workspace in the
/// repository `origin` keys that has `branch`, or, for a start that names
/// none, that works `issue`, as a new workspace reopens its issue's.
fn reopens(listed: &Listed, origin: &str, branch: Option<&str>, issue: Option<u64>) -> bool {
    let space = &listed.space;
    let in_origin = (space.repository.as_ref())
        .and_then(|repository| repository.origin.as_deref())
        .is_some_and(|listed| shoal_protocol::repository::url_key(listed) == origin);
    let Some(worktree) = space.worktree.as_ref().filter(|_| in_origin) else {
        return false;
    };
    let on_branch = branch.is_some_and(|branch| {
        (worktree.branch.as_ref()).is_some_and(|listed| listed.as_str() == branch)
    });
    let works = branch.is_none()
        && issue
            .is_some_and(|issue| (space.worked_issues()).any(|item| item.number().get() == issue));
    on_branch || works
}

/// A launch a fact fixes on a machine other than the one its caller named
/// starts its agent there detached, as placement's would.
pub(super) fn fix_on(launch: &mut Launch, machine: &Member) {
    if launch.machine.is_none() {
        launch.here = false;
    }
    launch.machine = Some(machine.id.to_string());
}

/// The branch the launch names, with `--branch` or a branch link.
fn named_branch(launch: &Launch) -> Option<String> {
    if let Some(branch) = &launch.branch {
        return Some(branch.clone());
    }
    match launches::decided_target(launch).ok().flatten() {
        Some(StartTarget::Branch { branch, .. }) => Some(branch),
        _ => None,
    }
}

/// What needs the caller's machine, as the launch records it.
fn needs_here(launch: &Launch, caller: &Caller) -> Option<&'static str> {
    if launch.needs_this_machine {
        Some("the agent its caller runs")
    } else if launch.here && !caller.attaches_elsewhere() {
        Some("--here")
    } else if launch.path.is_some() {
        Some("--path")
    } else if launch.base.as_deref().is_some_and(names_space) {
        Some("a --base that names a space")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
