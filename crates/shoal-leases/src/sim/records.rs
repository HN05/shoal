//! The rows of `simulators`: a simulator's state and owners in columns,
//! which the owner index covers, and its other fields in its record.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::acquirers::Acquirer;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::{Tied, Transition};

use super::{Simulator, SimulatorState};
use crate::time::UnixTime;

const ALL: &str =
    "SELECT id,state,workspace_id,last_workspace_id,record FROM simulators ORDER BY id";
// Keep the expression identical to the schema index. An optional-parameter OR
// would prevent SQLite from seeking directly to the owner's records.
const OWNED: &str = "SELECT id,state,workspace_id,last_workspace_id,record FROM simulators
    WHERE coalesce(workspace_id, last_workspace_id) = ?1
    ORDER BY id";

shoal_store::stored_record! {
    /// A simulator, as its row keeps it beside its state and owners.
    SimulatorRecord(Record) in simulators.record;
    samples = tests::records();
}

/// A simulator's fields that its columns do not hold.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Record {
    udid: Option<String>,
    device: String,
    runtime: String,
    lease_name: Option<String>,
    reason: Option<String>,
    last_used: UnixTime,
    error: Option<String>,
    installed_apps: Option<usize>,
    acquirer: Acquirer,
}

pub(crate) fn list(db: &Connection, owner: Option<&SpaceId>) -> Result<Vec<Simulator>> {
    let mut statement = db.prepare(if owner.is_some() { OWNED } else { ALL })?;
    let mut rows = match owner {
        Some(owner) => statement.query([owner])?,
        None => statement.query([])?,
    };
    let mut simulators = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        #[cfg(test)]
        DECODED_RECORDS.with(|count| count.set(count.get() + 1));
        simulators
            .push(simulator(id.clone(), row).with_context(|| format!("decode simulator {id}"))?);
    }
    Ok(simulators)
}

/// The simulator `id` that `row`, as [`ALL`] selects it, holds.
fn simulator(id: String, row: &Row<'_>) -> Result<Simulator> {
    let record = row.get::<_, Json<SimulatorRecord>>(4)?.into_inner();
    Ok(Simulator {
        id,
        udid: record.udid,
        device: record.device,
        runtime: record.runtime,
        workspace_id: row.get(2)?,
        last_workspace_id: row.get(3)?,
        lease_name: record.lease_name,
        reason: record.reason,
        state: row.get(1)?,
        last_used: record.last_used,
        error: record.error,
        installed_apps: record.installed_apps,
        acquirer: record.acquirer,
    })
}

shoal_store::lifecycle! {
    /// Where a managed simulator stands. A claim of a new device records it
    /// `booting`.
    pub(crate) SimulatorLifecycle(SimulatorState) in simulators.state by id: String {
        Idle => Booting;
        Booting => Leased, Failed;
        Leased => Idle;
    }
}

/// Record the new simulator `sim`, which a claim created.
pub(crate) fn insert(db: &Write<'_>, sim: &Simulator) -> Result<()> {
    let (state, columns) = (sim.state, Columns::of(sim));
    db.execute(
        "INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record)
            VALUES (?1,?2,?3,?4,?5)",
        params![
            sim.id,
            state,
            columns.workspace_id,
            columns.last_workspace_id,
            columns.record
        ],
    )?;
    Ok(())
}

/// Record the claim `sim` of an idle device it reuses.
pub(crate) fn record_claimed(db: &Write<'_>, sim: &Simulator) -> Result<()> {
    match move_to(db, sim, &[SimulatorState::Idle], SimulatorState::Booting)? {
        Transition::Moved => Ok(()),
        Transition::Stale(state) => bail!("simulator {} is {state} now; acquire again", sim.id),
        Transition::Gone => bail!("simulator {} was deleted; acquire again", sim.id),
    }
}

/// Record what the boot of the claimed `sim` reached: the device simctl
/// created for it, then the state its boot ended in.
pub(crate) fn record_boot(db: &Write<'_>, sim: &Simulator) -> Result<()> {
    match move_to(db, sim, &[SimulatorState::Booting], sim.state)? {
        Transition::Moved => Ok(()),
        Transition::Stale(state) => bail!("simulator {} became {state} while it booted", sim.id),
        Transition::Gone => bail!("simulator {} was deleted while it booted", sim.id),
    }
}

/// Record the device simctl has for `sim`, which its record lacked, unless
/// another path deleted it.
pub(crate) fn record_found_device(db: &Write<'_>, sim: &Simulator) -> Result<()> {
    match move_to(db, sim, &[sim.state], sim.state)? {
        Transition::Moved | Transition::Gone => Ok(()),
        Transition::Stale(state) => {
            bail!(
                "simulator {} became {state} while its device was found",
                sim.id
            )
        }
    }
}

/// Record who holds the lease of `sim` now. Whether its lease was still
/// there to record: a release that went first already made the device the
/// user's.
pub(crate) fn record_holder(db: &Write<'_>, sim: &Simulator) -> Result<bool> {
    match move_to(db, sim, &[sim.state], sim.state)? {
        Transition::Moved => Ok(true),
        Transition::Gone | Transition::Stale(SimulatorState::Idle) => Ok(false),
        Transition::Stale(state) => bail!("simulator lease {} became {state}", sim.id),
    }
}

/// Record the release of the leased `sim`, which left it idle. Whether it
/// released it: none when another release went first.
pub(crate) fn record_released(db: &Write<'_>, sim: &Simulator) -> Result<bool> {
    match move_to(db, sim, &[SimulatorState::Leased], SimulatorState::Idle)? {
        Transition::Moved => Ok(true),
        Transition::Gone | Transition::Stale(SimulatorState::Idle) => Ok(false),
        Transition::Stale(state) => {
            bail!(
                "simulator lease {} became {state} while it was released",
                sim.id
            )
        }
    }
}

/// Move `sim` to `to` while it holds one of `from`, writing its other
/// columns in the move's own statement, where the journal's triggers read
/// them.
fn move_to(
    db: &Write<'_>,
    sim: &Simulator,
    from: &[SimulatorState],
    to: SimulatorState,
) -> Result<Transition<SimulatorState>> {
    let columns = Columns::of(sim);
    let tied: [Tied<'_>; 3] = [
        ("workspace_id", &columns.workspace_id),
        ("last_workspace_id", &columns.last_workspace_id),
        ("record", &columns.record),
    ];
    SimulatorLifecycle::transition_with(db, &sim.id, from, to, &tied)
}

/// The columns of a simulator besides its ID and state.
struct Columns {
    workspace_id: Option<SpaceId>,
    last_workspace_id: Option<SpaceId>,
    record: Json<SimulatorRecord>,
}

impl Columns {
    fn of(sim: &Simulator) -> Self {
        let Simulator {
            id: _,
            udid,
            device,
            runtime,
            workspace_id,
            last_workspace_id,
            lease_name,
            reason,
            state: _,
            last_used,
            error,
            installed_apps,
            acquirer,
        } = sim.clone();
        let record = Record {
            udid,
            device,
            runtime,
            lease_name,
            reason,
            last_used,
            error,
            installed_apps,
            acquirer,
        };
        Self {
            workspace_id,
            last_workspace_id,
            record: Json::new(record),
        }
    }
}

pub(crate) fn delete(db: &Write<'_>, id: &str) -> Result<()> {
    db.execute("DELETE FROM simulators WHERE id=?1", [id])?;
    Ok(())
}

#[cfg(test)]
thread_local! {
    static DECODED_RECORDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
