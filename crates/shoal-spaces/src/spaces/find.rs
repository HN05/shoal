use crate::{Spaces, daemon::Daemon, scope::Caller};
use anyhow::{Result, anyhow, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::{
    hub::directory::HubView,
    model::{FoundSpace, FoundSpaces},
};

use crate::{
    forge::items::{link::LinkKind, reference::ItemInput},
    model::SpaceTarget,
};

mod decide;

use decide::{Here, Wanted};

impl Spaces {
    pub async fn find_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        target: &SpaceTarget,
    ) -> Result<FoundSpaces> {
        let spaces = self.listed_spaces(daemon, caller, Question::Read).await?;
        let queued = daemon.coordination_daemon().queue().queue_entries().await?;
        let machine = daemon.machines().machine_name().await;
        let here = Here {
            spaces: &spaces,
            machine: &machine,
            queued: &queued,
        };
        match target {
            SpaceTarget::Item { kind, input } => {
                (self.owning_spaces(daemon, caller, *kind, input, &here)).await
            }
            SpaceTarget::Resource { name } => Ok(FoundSpaces {
                spaces: self.holding_workspaces(name, &here)?,
                unreachable: None,
            }),
        }
    }

    async fn owning_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        kind: LinkKind,
        input: &ItemInput,
        here: &Here<'_>,
    ) -> Result<FoundSpaces> {
        let wanted = Wanted::of(kind, input)?;
        let mut owners = decide::owners_here(&wanted, here);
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

    fn holding_workspaces(&self, name: &str, here: &Here<'_>) -> Result<Vec<FoundSpace>> {
        let leases = self.records.leases();
        let holding = leases.leasing_workspaces(&self.store.state(), name);
        let found: Vec<FoundSpace> = (here.spaces.iter())
            .filter(|space| holding.contains(&space.id))
            .map(|space| here.found(space, None))
            .collect();
        ensure!(!found.is_empty(), "no workspace holds resource {name}");
        Ok(found)
    }
}

fn with_left_out(error: anyhow::Error, unreachable: Option<&str>) -> anyhow::Error {
    match unreachable {
        Some(unreachable) => {
            anyhow!("{error:#}; the other machines' spaces are left out: {unreachable}")
        }
        None => error,
    }
}

async fn other_machines(daemon: &dyn Daemon, caller: &Caller) -> (Option<HubView>, Option<String>) {
    match daemon.hub().hub_view(caller, Question::Read).await {
        Ok(view) => (view, None),
        Err(error) => (None, Some(format!("{error:#}"))),
    }
}
