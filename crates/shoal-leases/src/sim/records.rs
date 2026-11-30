//! The rows of `simulators`: a simulator's state and owners in columns,
//! which the owner index covers, and its other fields in its record.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::acquirers::Acquirer;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::{Tied, Transition};

use super::{SimRelease, Simulator, SimulatorExt, SimulatorState};
use crate::time::UnixTime;

const ONE: &str =
    "SELECT id,state,workspace_id,last_workspace_id,record FROM simulators WHERE id=?1";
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

/// Claim the idle device `id` with `claim`, as the store holds it. The
/// simulator as claimed.
pub(crate) fn record_claimed(
    db: &Write<'_>,
    id: &str,
    claim: impl FnOnce(&mut Simulator),
) -> Result<Simulator> {
    let Some(mut sim) = find(db, id)? else {
        bail!("simulator {id} was deleted; acquire again");
    };
    if sim.state != SimulatorState::Idle {
        bail!("simulator {id} is {} now; acquire again", sim.state);
    }
    claim(&mut sim);
    write(db, &sim, SimulatorState::Idle)?;
    Ok(sim)
}

/// Record with `boot` what the boot of the device `id` for the lease `name`
/// of `owner` reached: the device simctl created for it, then the state
/// its boot ended in. The simulator as recorded.
pub(crate) fn record_boot(
    db: &Write<'_>,
    id: &str,
    (owner, name): (&SpaceId, &str),
    boot: impl FnOnce(&mut Simulator),
) -> Result<Simulator> {
    let Some(mut sim) = find(db, id)? else {
        bail!("simulator {id} was deleted while it booted");
    };
    if sim.state != SimulatorState::Booting {
        bail!("simulator {id} became {} while it booted", sim.state);
    }
    if !sim.is_leased_by(owner, name) {
        bail!("simulator {id} went to another lease while it booted");
    }
    boot(&mut sim);
    write(db, &sim, SimulatorState::Booting)?;
    Ok(sim)
}

/// Record `udid`, the device simctl has for the simulator `id`, unless
/// another path deleted it or found its device first.
pub(crate) fn record_found_device(db: &Write<'_>, id: &str, udid: &str) -> Result<()> {
    let Some(mut sim) = find(db, id)? else {
        return Ok(());
    };
    if sim.udid.is_some() {
        return Ok(());
    }
    sim.udid = Some(udid.into());
    write(db, &sim, sim.state)
}

/// Every state of a device that a lease holds.
pub(crate) const HELD: [SimulatorState; 3] = [
    SimulatorState::Booting,
    SimulatorState::Leased,
    SimulatorState::Failed,
];

/// Give the lease `name` of `owner` on the device `id`, while it holds one
/// of `from`, the holder `holder` picks for its current one. The simulator
/// as recorded, or none when the lease ended.
pub(crate) fn record_holder(
    db: &Write<'_>,
    id: &str,
    (owner, name): (&SpaceId, &str),
    from: &[SimulatorState],
    holder: impl FnOnce(&Acquirer) -> Acquirer,
) -> Result<Option<Simulator>> {
    let Some(mut sim) = find(db, id)?.filter(|sim| sim.is_leased_by(owner, name)) else {
        return Ok(None);
    };
    if !from.contains(&sim.state) {
        bail!("simulator lease {name} is {} now", sim.state);
    }
    sim.acquirer = holder(&sim.acquirer);
    write(db, &sim, sim.state)?;
    Ok(Some(sim))
}

/// Release the lease `name` of `owner` on the device `id`, leaving the
/// device idle with `installed_apps`, unless `holder` names an acquirer the
/// lease no longer has.
pub(crate) fn record_released(
    db: &Write<'_>,
    id: &str,
    (owner, name): (&SpaceId, &str),
    holder: Option<&Acquirer>,
    installed_apps: Option<usize>,
) -> Result<SimRelease> {
    let Some(mut sim) = find(db, id)?.filter(|sim| sim.is_leased_by(owner, name)) else {
        // Another release went first.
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
    write(db, &sim, SimulatorState::Leased)?;
    Ok(SimRelease::Released(Some(Box::new(sim))))
}

/// The simulator `id`.
fn find(db: &Connection, id: &str) -> Result<Option<Simulator>> {
    let mut statement = db.prepare(ONE)?;
    let mut rows = statement.query([id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let sim = simulator(id.into(), row).with_context(|| format!("decode simulator {id}"))?;
    Ok(Some(sim))
}

/// Write `sim`, which this transaction read in the state `read`, moving it
/// to the state it holds now.
fn write(db: &Write<'_>, sim: &Simulator, read: SimulatorState) -> Result<()> {
    let moved = move_to(db, sim, &[read], sim.state)?;
    ensure!(
        moved == Transition::Moved,
        "simulator {} is {moved:?} in the transaction that read it",
        sim.id
    );
    Ok(())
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
