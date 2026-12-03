//! Finding the spaces whose own work is an issue, PR or CI run, on every
//! machine, or this machine's workspaces that hold a resource.
use crate::{Spaces, daemon::Daemon, scope::Caller};
use anyhow::{Result, anyhow, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::directory::HubView,
    model::{FoundSpace, FoundSpaces},
};

use crate::{
    forge::items::{link::LinkKind, reference::ItemInput},
    model::{Space, SpaceTarget},
};

mod decide;

use decide::Wanted;

impl Spaces {
    /// The spaces `target` finds among those `caller` sees.
    pub async fn find_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        target: &SpaceTarget,
    ) -> Result<FoundSpaces> {
        let here = daemon
            .coordination()
            .visible_spaces(daemon.coordination_daemon(), caller)
            .await?;
        let machine = daemon.machines().machine_name().await;
        match target {
            SpaceTarget::Item { kind, input } => {
                (self.owning_spaces(daemon, caller, *kind, input, &here, &machine)).await
            }
            SpaceTarget::Resource { name } => Ok(FoundSpaces {
                spaces: self.holding_workspaces(name, &here, &machine).await?,
                unreachable: None,
            }),
        }
    }

    /// The spaces here, and on the other machines the hub lists, whose own
    /// work the item `input` names is.
    async fn owning_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        kind: LinkKind,
        input: &ItemInput,
        here: &[Space],
        machine: &str,
    ) -> Result<FoundSpaces> {
        let wanted = Wanted::of(kind, input)?;
        let mut owners = decide::owners_here(&wanted, here, machine);
        let (view, unreachable) = match wanted.listed_elsewhere() {
            true => other_machines(daemon, caller).await,
            false => (None, None),
        };
        if let Some(view) = &view {
            owners.extend(decide::owners_elsewhere(&wanted, view));
        }
        let spaces = (decide::found(&wanted, owners))
            .map_err(|error| with_left_out(error, unreachable.as_deref()))?;
        Ok(FoundSpaces {
            spaces,
            unreachable,
        })
    }

    /// Keeps the order of `among`.
    async fn holding_workspaces(
        &self,
        name: &str,
        among: &[Space],
        machine: &str,
    ) -> Result<Vec<FoundSpace>> {
        let (owned, records) = (name.to_owned(), self.records.clone());
        let holding: Vec<SpaceId> = self
            .store
            .read(move |db| records.leases().leasing_workspaces(db, &owned))
            .await?;
        let found: Vec<FoundSpace> = (among.iter())
            .filter(|space| holding.contains(&space.id))
            .map(|space| decide::found_here(space, machine, None))
            .collect();
        ensure!(!found.is_empty(), "no workspace holds resource {name}");
        Ok(found)
    }
}

/// `error`, saying the other machines' spaces were left out when the hub
/// could not be asked, for the reason `unreachable`.
fn with_left_out(error: anyhow::Error, unreachable: Option<&str>) -> anyhow::Error {
    match unreachable {
        Some(unreachable) => {
            anyhow!("{error:#}; the other machines' spaces are left out: {unreachable}")
        }
        None => error,
    }
}

/// The other machines' spaces `caller` sees, none off a hub, or else why
/// the hub could not be asked.
async fn other_machines(daemon: &dyn Daemon, caller: &Caller) -> (Option<HubView>, Option<String>) {
    match daemon.hub().hub_view(caller).await {
        Ok(view) => (view, None),
        Err(error) => (None, Some(format!("{error:#}"))),
    }
}
