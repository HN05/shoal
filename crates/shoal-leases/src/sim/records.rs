use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::events::{SimulatorEvent, SpaceEvent};
use shoal_store::kinds::{Index, Lifecycle};
use shoal_store::{Key, State, Write};

use super::{SimRelease, Simulator, SimulatorExt, SimulatorState};
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) SimulatorKind(StoredSimulator) kind simulators {
        const INDEXES: &'static [Index<StoredSimulator>] = &[BY_OWNER];
        const LIFECYCLE: Option<Lifecycle<StoredSimulator>> = Some(Lifecycle {
            field: "state",
            state: |sim| sim.state.as_str(),
            moves: &[
                (SimulatorState::Idle.as_str(), SimulatorState::Booting.as_str()),
                (SimulatorState::Booting.as_str(), SimulatorState::Leased.as_str()),
                (SimulatorState::Booting.as_str(), SimulatorState::Failed.as_str()),
                (SimulatorState::Leased.as_str(), SimulatorState::Idle.as_str()),
            ],
        });

        fn key(sim: &StoredSimulator) -> Key {
            Key::new(sim.id.as_str())
        }

        fn space(sim: &StoredSimulator) -> Option<SpaceId> {
            sim.workspace_id.clone()
        }

        fn removal_event(sim: &StoredSimulator) -> Option<(SpaceId, SpaceEvent)> {
            released(sim)
        }

        fn change_event(
            old: Option<&StoredSimulator>,
            new: &StoredSimulator,
        ) -> Option<(SpaceId, SpaceEvent)> {
            let was_leased = old.is_some_and(StoredSimulator::leased);
            match (was_leased, new.leased()) {
                (false, true) => {
                    let simulator = Box::new(new.event());
                    Some((new.workspace_id.clone()?, SpaceEvent::SimulatorAcquired { simulator }))
                }
                (true, false) => released(old?),
                _ => None,
            }
        }
    }
    schema = crate::SCHEMA;
    writer = SimulatorWriter;
    samples = tests::simulators();
}

/// The owner is the workspace that holds a simulator, else the one that last
/// did.
const BY_OWNER: Index<StoredSimulator> = Index {
    name: "by_owner",
    key: |sim| {
        let owner = sim
            .workspace_id
            .as_ref()
            .or(sim.last_workspace_id.as_ref())?;
        Some(Key::new(owner.as_str()))
    },
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredSimulator {
    id: String,
    state: SimulatorState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_workspace_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    udid: Option<String>,
    device: String,
    runtime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lease_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    last_used: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installed_apps: Option<usize>,
    acquirer: Acquirer,
}

impl StoredSimulator {
    fn of(sim: &Simulator) -> Self {
        let Simulator {
            id,
            udid,
            device,
            runtime,
            workspace_id,
            last_workspace_id,
            lease_name,
            reason,
            state,
            last_used,
            error,
            installed_apps,
            acquirer,
        } = sim.clone();
        Self {
            id,
            state,
            workspace_id,
            last_workspace_id,
            udid,
            device,
            runtime,
            lease_name,
            reason,
            last_used,
            error,
            installed_apps,
            acquirer,
        }
    }

    fn simulator(&self) -> Simulator {
        Simulator {
            id: self.id.clone(),
            udid: self.udid.clone(),
            device: self.device.clone(),
            runtime: self.runtime.clone(),
            workspace_id: self.workspace_id.clone(),
            last_workspace_id: self.last_workspace_id.clone(),
            lease_name: self.lease_name.clone(),
            reason: self.reason.clone(),
            state: self.state,
            last_used: self.last_used,
            error: self.error.clone(),
            installed_apps: self.installed_apps,
            acquirer: self.acquirer.clone(),
        }
    }

    fn leased(&self) -> bool {
        self.state == SimulatorState::Leased
    }

    fn event(&self) -> SimulatorEvent {
        SimulatorEvent {
            name: self.lease_name.clone().unwrap_or_default(),
            udid: self.udid.clone(),
            device: self.device.clone(),
            runtime: self.runtime.clone(),
        }
    }
}

fn released(sim: &StoredSimulator) -> Option<(SpaceId, SpaceEvent)> {
    if !sim.leased() {
        return None;
    }
    let simulator = Box::new(sim.event());
    Some((
        sim.workspace_id.clone()?,
        SpaceEvent::SimulatorReleased { simulator },
    ))
}

pub(crate) fn list(state: &State, owner: Option<&SpaceId>) -> Vec<Simulator> {
    let mut simulators: Vec<Simulator> = match owner {
        Some(owner) => (state.find::<SimulatorKind>(&BY_OWNER, &Key::new(owner.as_str())))
            .map(StoredSimulator::simulator)
            .collect(),
        None => (state.all::<SimulatorKind>())
            .map(StoredSimulator::simulator)
            .collect(),
    };
    simulators.sort_by(|a, b| a.id.cmp(&b.id));
    simulators
}

pub(crate) fn holders(state: &State) -> impl Iterator<Item = &SpaceId> {
    (state.all::<SimulatorKind>()).filter_map(|sim| sim.workspace_id.as_ref())
}

pub fn leasing_workspaces(state: &State) -> Vec<SpaceId> {
    let mut leasing: Vec<SpaceId> = (state.all::<SimulatorKind>())
        .filter(|sim| sim.leased())
        .filter_map(|sim| sim.workspace_id.clone())
        .collect();
    leasing.sort();
    leasing.dedup();
    leasing
}

pub(crate) fn insert(tx: &Write<'_>, sim: &Simulator) {
    put(tx, sim);
}

pub(crate) fn record_claimed(
    tx: &Write<'_>,
    id: &str,
    claim: impl FnOnce(&mut Simulator),
) -> Result<Simulator> {
    let Some(mut sim) = find(&tx.state(), id) else {
        bail!("simulator {id} was deleted; acquire again");
    };
    if sim.state != SimulatorState::Idle {
        bail!("simulator {id} is {} now; acquire again", sim.state);
    }
    claim(&mut sim);
    put(tx, &sim);
    Ok(sim)
}

pub(crate) fn record_boot(
    tx: &Write<'_>,
    id: &str,
    (owner, name): (&SpaceId, &str),
    boot: impl FnOnce(&mut Simulator),
) -> Result<Simulator> {
    let Some(mut sim) = find(&tx.state(), id) else {
        bail!("simulator {id} was deleted while it booted");
    };
    if sim.state != SimulatorState::Booting {
        bail!("simulator {id} became {} while it booted", sim.state);
    }
    if !sim.is_leased_by(owner, name) {
        bail!("simulator {id} went to another lease while it booted");
    }
    boot(&mut sim);
    put(tx, &sim);
    Ok(sim)
}

pub(crate) fn record_found_device(tx: &Write<'_>, id: &str, udid: &str) {
    let Some(mut sim) = find(&tx.state(), id) else {
        return;
    };
    if sim.udid.is_some() {
        return;
    }
    sim.udid = Some(udid.into());
    put(tx, &sim);
}

pub(crate) const HELD: [SimulatorState; 3] = [
    SimulatorState::Booting,
    SimulatorState::Leased,
    SimulatorState::Failed,
];

pub(crate) fn record_holder(
    tx: &Write<'_>,
    id: &str,
    (owner, name): (&SpaceId, &str),
    from: &[SimulatorState],
    holder: impl FnOnce(&Acquirer) -> Acquirer,
) -> Result<Option<Simulator>> {
    let Some(mut sim) = find(&tx.state(), id).filter(|sim| sim.is_leased_by(owner, name)) else {
        return Ok(None);
    };
    if !from.contains(&sim.state) {
        bail!("simulator lease {name} is {} now", sim.state);
    }
    sim.acquirer = holder(&sim.acquirer);
    put(tx, &sim);
    Ok(Some(sim))
}

pub(crate) fn record_released(
    tx: &Write<'_>,
    id: &str,
    (owner, name): (&SpaceId, &str),
    holder: Option<&Acquirer>,
    installed_apps: Option<usize>,
) -> Result<SimRelease> {
    let Some(mut sim) = find(&tx.state(), id).filter(|sim| sim.is_leased_by(owner, name)) else {
        return Ok(SimRelease::Released(None));
    };
    if holder.is_some_and(|holder| sim.acquirer != *holder) {
        return Ok(SimRelease::Kept);
    }
    if sim.state != SimulatorState::Leased {
        bail!(
            "simulator lease {name} became {} while it was released",
            sim.state
        );
    }
    sim.release(installed_apps);
    put(tx, &sim);
    Ok(SimRelease::Released(Some(Box::new(sim))))
}

fn find(state: &State, id: &str) -> Option<Simulator> {
    (state.get::<SimulatorKind>(&Key::new(id))).map(StoredSimulator::simulator)
}

fn put(tx: &Write<'_>, sim: &Simulator) {
    tx.put(&SimulatorWriter::new(), StoredSimulator::of(sim));
}

pub(crate) fn delete(tx: &Write<'_>, id: &str) {
    tx.remove(&SimulatorWriter::new(), &Key::new(id));
}

#[cfg(test)]
mod tests;
