//! Where a launch goes that waits for spaces: a machine's queue waits only
//! for that machine's own spaces, so the launch starts where they run. See
//! `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_protocol::hub::Member;
use shoal_protocol::launches::Launch;
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;

use crate::model::SpaceKind;
use crate::scope::{Caller, Requester};
use shoal_ids::space_ids::SpaceId;

/// The machine a launch starts on, as far as it is chosen before its
/// blockers are read.
#[derive(Debug)]
pub(super) enum Chosen {
    /// Placement chooses it.
    Open,
    /// This machine, which the launch needs.
    Here,
    /// The other machine the launch names.
    Machine(Box<Member>),
}

/// Where a space that a launch waits for runs.
#[derive(Debug)]
pub(super) enum Holder {
    Here,
    /// Another machine of the hub, in the caller's scope.
    Elsewhere(Box<Member>),
}

impl Spaces {
    /// Sends a launch that placement would choose a machine for to the one
    /// machine that runs the spaces it waits for. Refuses one whose spaces
    /// run where it cannot start, or that goes into a workspace here.
    pub(super) async fn follow_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: Option<&Caller>,
    ) -> Result<()> {
        let Some(machine) = self.blockers_machine(daemon, launch, caller).await? else {
            return Ok(());
        };
        if self
            .opens_existing_here(daemon, launch, &machine, caller)
            .await?
        {
            bail!(reopen_refusal(&machine));
        }
        start_on(launch, &machine);
        Ok(())
    }

    /// Names in `launch` the machine its blockers send it to, before a
    /// terminal has picked what the start leaves open, such as its mode or
    /// issue: whether it goes into a workspace here waits for
    /// [`Self::follow_blockers`] as it launches.
    pub(in crate::launches) async fn route_to_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: Option<&Caller>,
    ) -> Result<()> {
        if let Some(machine) = self.blockers_machine(daemon, launch, caller).await? {
            start_on(launch, &machine);
        }
        Ok(())
    }

    /// The other machine that runs the spaces the launch waits for, where
    /// it can start there. A launch forwarded here waits for this machine's
    /// spaces, as its blocker check reads them.
    async fn blockers_machine(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
    ) -> Result<Option<Member>> {
        if launch.forwarded.is_some() {
            return Ok(None);
        }
        let held = self.blocker_holders(daemon, launch, caller).await?;
        let elsewhere = (held.iter()).any(|(_, holder)| matches!(holder, Holder::Elsewhere(_)));
        if !elsewhere {
            return Ok(None);
        }
        let chosen = self.chosen_machine(daemon, launch, caller).await?;
        machine_for_blockers(&chosen, &held)
    }

    /// Each space the launch waits for, by the selector it names it with,
    /// that runs here or, in `caller`'s scope, on another machine.
    async fn blocker_holders(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
    ) -> Result<Vec<(String, Holder)>> {
        let mut held = Vec::new();
        for named in &launch.blockers {
            let Ok(Blocker::Space(named)) = named.parse() else {
                continue;
            };
            let Ok(selector) = SpaceSelector::parse(&named) else {
                continue;
            };
            if let Some(id) = self.held_space_id(&selector).await? {
                if reached_here(daemon, &id, caller).await? {
                    held.push((named, Holder::Here));
                }
            } else if let Some(machine) = reached_elsewhere(daemon, &selector, caller).await? {
                held.push((named, Holder::Elsewhere(Box::new(machine))));
            }
        }
        Ok(held)
    }

    /// Placement chooses for a launch that names no machine and needs
    /// nothing of this one that another machine cannot be given, as a
    /// copy and a fork can.
    async fn chosen_machine(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
    ) -> Result<Chosen> {
        if let Some(machine) = self.machine_elsewhere(daemon, launch).await? {
            return Ok(Chosen::Machine(Box::new(machine)));
        }
        let open = launch.machine.is_none()
            && !launch.needs_this_machine
            && (!launch.here || caller.attaches_elsewhere())
            && launch.in_workspace.is_none()
            && launch.path.is_none()
            && launch.setup.is_none();
        Ok(if open { Chosen::Open } else { Chosen::Here })
    }

    /// Whether the launch, in the mode and kind of space `machine` gives it,
    /// goes into a workspace here: the one with the branch it names, its CI
    /// run's or the one its issue reopens. Not for one in a repository this
    /// machine has not registered, which has none here; nor yet for one
    /// whose mode a terminal has yet to pick, which the launch decides once
    /// it is picked. Refused where this machine refuses the start, as one
    /// that stays here would be.
    async fn opens_existing_here(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        machine: &Member,
        caller: Option<&Caller>,
    ) -> Result<bool> {
        let mut there = launch.clone();
        start_on(&mut there, machine);
        self.select_launch_spaces(daemon, &mut there).await?;
        if self.inherits_unregistered(daemon, &there).await? {
            return Ok(false);
        }
        self.settle_launch_run(daemon, &mut there, caller).await?;
        let Some(shape) = self.checked_shape(daemon, &there, caller).await? else {
            return Ok(false);
        };
        if shape.kind != SpaceKind::Workspace {
            return Ok(false);
        }
        let here = Launch {
            machine: None,
            ..there
        };
        let opened = self.opened_workspace(daemon, &here, caller);
        Ok(opened.await?.is_some())
    }
}

/// That machine starts the agent detached, as placement's would.
fn start_on(launch: &mut Launch, machine: &Member) {
    launch.machine = Some(machine.id.to_string());
    launch.here = false;
}

/// Whether `caller` reaches the space `id` of this machine.
async fn reached_here(daemon: &dyn Daemon, id: &SpaceId, caller: Option<&Caller>) -> Result<bool> {
    match caller {
        Some(caller) => {
            (daemon.coordination())
                .reaches(daemon.coordination_daemon(), caller, id)
                .await
        }
        None => Ok(true),
    }
}

/// The other machine the hub lists the space on, where `caller` reaches it.
/// A hub that cannot be asked lists none, so a blocker this machine holds
/// as a queued agent still holds the launch here.
async fn reached_elsewhere(
    daemon: &dyn Daemon,
    selector: &SpaceSelector,
    caller: Option<&Caller>,
) -> Result<Option<Member>> {
    let Ok(Some((machine, listed))) = daemon.hub().machine_of(selector).await else {
        return Ok(None);
    };
    let reached = match caller {
        Some(caller) => (daemon.hub().reaches_elsewhere(caller, &listed.space.id)).await?,
        None => true,
    };
    Ok(reached.then_some(machine))
}

/// The machine a launch `chosen` so goes to for the spaces it waits for,
/// which `held` says where they run; none where it starts as chosen.
/// Refused where they run on a machine it does not start on, one that is
/// not connected, or several.
pub(super) fn machine_for_blockers(
    chosen: &Chosen,
    held: &[(String, Holder)],
) -> Result<Option<Member>> {
    let mut elsewhere = held.iter().filter_map(|(_, holder)| match holder {
        Holder::Elsewhere(machine) => Some(&**machine),
        Holder::Here => None,
    });
    let Some(first) = elsewhere.next() else {
        return Ok(None);
    };
    let one = (held.iter()).all(|(_, holder)| match holder {
        Holder::Elsewhere(machine) => machine.id == first.id,
        Holder::Here => false,
    });
    match chosen {
        Chosen::Open if one && first.connected => Ok(Some(first.clone())),
        Chosen::Machine(named) if one && named.id == first.id => Ok(None),
        _ => bail!(refusal(held, one.then_some(first))),
    }
}

/// Names where each space runs, and the machine to start on where they all
/// run on `one`, once it connects.
fn refusal(held: &[(String, Holder)], one: Option<&Member>) -> String {
    let wheres = wheres(held);
    let rule = "a start waits only for the spaces of the machine it starts on";
    match one {
        Some(machine) => {
            let when = (!machine.connected).then_some(" once it connects");
            format!(
                "{wheres}, and {rule}: start it there with --machine {}{}",
                machine.name,
                when.unwrap_or_default()
            )
        }
        None => format!("{rule}, and its blockers run on several: {wheres}"),
    }
}

/// For a start that goes into a workspace of this machine.
fn reopen_refusal(machine: &Member) -> String {
    format!(
        "the start goes into a workspace of this machine, but the spaces it waits for run on machine {}, and a start waits only for the spaces of the machine it starts on",
        machine.name
    )
}

fn wheres(held: &[(String, Holder)]) -> String {
    (held.iter())
        .map(|(named, holder)| match holder {
            Holder::Here => format!("{named} runs on this machine"),
            Holder::Elsewhere(machine) => format!("{named} runs on machine {}", machine.name),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
