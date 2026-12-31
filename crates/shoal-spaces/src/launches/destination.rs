//! `docs/design/hub.md` (Placement) states the rules.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::forge::items::reference::ItemInput;
use shoal_protocol::hub::{Member, directory::Listed};
use shoal_protocol::launches::{Launch, SpaceChoice, StartTarget};
use shoal_protocol::model::{Access, WorktreeSelector};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

use crate::replicas::Whereabouts;
use crate::scope::{Caller, Requester};
use crate::workspace::base_space::names_space;
use shoal_core::launches;

pub(crate) mod decide;

pub(crate) use decide::{Destination, Machine};
use decide::{Facts, Located, LocatedWorktree};

impl Spaces {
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
        let mut facts = Facts {
            named: self.named_destination(daemon, launch).await?,
            needs_here: needs_here(launch, caller),
            in_workspace: self.located_in(daemon, launch, caller).await?,
            reopened: self.located_reopen(daemon, launch, caller).await?,
            copied: self.located_copy(daemon, launch, caller).await?,
            ..Facts::default()
        };
        // Once a rule fixes the machine, that one checks the access to the
        // worktrees, which it may give through its replica.
        if let Some(worktree) = &launch.write
            && decide::open(&facts)
        {
            let written = self.located_written(daemon, worktree, caller);
            facts.written = Some(written.await?);
        }
        if decide::open(&facts) {
            facts.offline_reads = self.offline_reads(daemon, launch, caller).await?;
            let worktrees = self.offline_read_worktrees(daemon, launch, caller);
            facts.offline_read_worktrees = worktrees.await?;
        }
        decide::destination(&facts)
    }

    /// A launch that placement sends elsewhere stays as it is until it
    /// launches.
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

    async fn offline_reads(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Vec<Located>> {
        let mut offline = Vec::new();
        for read in &launch.reads {
            let named = read.to_string();
            let located = self.space_located(daemon, read, &named, caller).await?;
            if let Some(located) = located
                && let Machine::Elsewhere(machine) = &located.machine
                && !machine.connected
            {
                offline.push(located);
            }
        }
        Ok(offline)
    }

    /// This machine for a worktree whose home is offline while it has a
    /// replica, and the home for one without. A worktree the caller may not
    /// read is refused first, so no refusal tells where it is.
    async fn offline_read_worktrees(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Vec<LocatedWorktree>> {
        let mut offline = Vec::new();
        for selector in &launch.read_worktrees {
            // The machine the start goes to refuses one no machine knows.
            let located = self.locate_worktree(daemon, selector).await;
            let Ok(Whereabouts::Elsewhere(elsewhere)) = located else {
                continue;
            };
            let home = crate::replicas::joined_machine(daemon, &elsewhere.home).await?;
            if home.connected {
                continue;
            }
            let from = (&elsewhere, &home);
            (self.check_home_gives(daemon, caller, from, Access::Read)).await?;
            let machine = match elsewhere.replica {
                Some(_) => Machine::Here,
                None => Machine::Elsewhere(Box::new(home)),
            };
            offline.push(LocatedWorktree {
                worktree: selector.to_string(),
                machine,
            });
        }
        Ok(offline)
    }

    /// The machine of the worktree's home, or this one while the home is
    /// offline and this machine has a replica. A worktree the caller may not
    /// write is refused first, so no refusal tells where it is.
    async fn located_written(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
        caller: &Caller,
    ) -> Result<LocatedWorktree> {
        let access = Access::Write;
        let machine = match self.locate_worktree(daemon, selector).await? {
            Whereabouts::Here(_) => {
                (self.check_home_access(daemon, caller, selector, access)).await?;
                Machine::Here
            }
            Whereabouts::Elsewhere(elsewhere) => {
                let home = crate::replicas::joined_machine(daemon, &elsewhere.home).await?;
                let from = (&elsewhere, &home);
                (self.check_home_gives(daemon, caller, from, access)).await?;
                match home.connected || elsewhere.replica.is_none() {
                    true => Machine::Elsewhere(Box::new(home)),
                    false => Machine::Here,
                }
            }
        };
        Ok(LocatedWorktree {
            worktree: selector.to_string(),
            machine,
        })
    }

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

    async fn located_reopen(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        if launch.write.is_some() {
            return Ok(None);
        }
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

    async fn starts_chat(&self, daemon: &dyn Daemon, launch: &Launch, caller: &Caller) -> bool {
        let mut here = Launch {
            machine: None,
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

    /// A mode only another machine defines still reopens the workspace with its
    /// branch here. This machine's refusal of the workspace refuses the start,
    /// as it would one that stays.
    async fn reopened_here(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Located>> {
        let mut here = Launch {
            machine: None,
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

    async fn launch_origin(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Option<shoal_protocol::repository::OriginKey> {
        if let Ok(Some(url)) = self.origin_elsewhere(daemon, launch, caller).await {
            return Some(shoal_protocol::repository::OriginKey::of(&url));
        }
        let found = self.found_repository(daemon, launch, caller).await.ok()??;
        found.origin_key()
    }
}

fn reopens(
    listed: &Listed,
    origin: &shoal_protocol::repository::OriginKey,
    branch: Option<&str>,
    issue: Option<u64>,
) -> bool {
    let space = &listed.space;
    let in_origin = (space.repository.as_ref())
        .and_then(|repository| repository.origin.as_ref())
        .is_some_and(|listed| listed == origin);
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

pub(super) fn fix_on(launch: &mut Launch, machine: &Member) {
    if launch.machine.is_none() {
        launch.here = false;
    }
    launch.machine = Some(machine.id.to_string());
}

fn named_branch(launch: &Launch) -> Option<String> {
    if let Some(branch) = &launch.branch {
        return Some(branch.clone());
    }
    match &launch.target {
        Some(StartTarget::Branch { branch, .. }) => Some(branch.clone()),
        _ => None,
    }
}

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
