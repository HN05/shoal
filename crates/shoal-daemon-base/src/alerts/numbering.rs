//! How this machine numbers its alerts in a hub's one sequence of alert
//! numbers, as `docs/design/hub.md` describes. A machine in no hub leaves
//! the numbers to the store.
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::{OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// The highest numbers of the hub's sequence this machine took and saw.
    NumberingRecord(Highest) in hub_alert_numbering.record;
    schema = crate::SCHEMA;
    samples = tests::highest();
}

/// The highest number an alert here took, and the highest another
/// machine's alert took that this machine saw.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
struct Highest {
    taken: i64,
    seen: i64,
}

/// The number a new alert takes from the hub's sequence; none while this
/// machine takes no part in one, where the store numbers it.
pub fn next(tx: &Write<'_>) -> Result<Option<i64>> {
    let Some(numbering) = load(tx)? else {
        return Ok(None);
    };
    let number = match free_spare(tx, &numbering)? {
        Some(spare) => used_spare(tx, spare)?,
        None => {
            let above = above_known(tx, &numbering)?;
            await_confirmation(tx, above)?;
            above
        }
    };
    took(tx, number)?;
    Ok(Some(number))
}

/// Remember that another machine's alert took `number`, which a number
/// this machine takes above its spares then passes.
pub fn saw(tx: &Write<'_>, number: i64) -> Result<()> {
    raise(tx, |highest| highest.seen = highest.seen.max(number))
}

/// Delete the read alert numbered `number` that was recorded before
/// `before`, as once the hub gives that number again. An alert recorded
/// since took the number after the hub gave it, so it stays.
pub fn displace(tx: &Write<'_>, number: i64, before: UnixTime) -> Result<()> {
    tx.execute(
        "DELETE FROM alerts WHERE id=?1 AND read=1 AND created_at<?2",
        params![number, before],
    )?;
    Ok(())
}

/// Give the alert `from` the number `to`, unless an alert here holds `to`
/// already; whether it did.
pub fn renumber(tx: &Write<'_>, from: i64, to: i64) -> Result<bool> {
    if super::exists(tx, to)? {
        return Ok(false);
    }
    let renumbered = tx.execute("UPDATE alerts SET id=?2 WHERE id=?1", params![from, to])? > 0;
    if renumbered {
        took(tx, to)?;
    }
    Ok(renumbered)
}

/// Keep `spares`, the numbers the hub gives this machine, as those new
/// alerts take, in place of any kept before. Once the hub first numbers
/// this machine's alerts, the highest number taken starts at the highest
/// the store gave, withdrawn or not.
pub fn keep_spares(tx: &Write<'_>, spares: &[i64]) -> Result<()> {
    let highest = Json::<NumberingRecord>::new(Highest {
        taken: store_numbered(tx)?,
        seen: 0,
    });
    tx.execute(
        "INSERT OR IGNORE INTO hub_alert_numbering(id, record) VALUES (1, ?1)",
        [highest],
    )?;
    tx.execute("DELETE FROM hub_alert_numbering_spares", [])?;
    let mut insert =
        tx.prepare("INSERT OR IGNORE INTO hub_alert_numbering_spares(number) VALUES (?1)")?;
    for spare in spares {
        insert.execute([spare])?;
    }
    Ok(())
}

/// The highest number the store gave an alert here, withdrawn or not, as
/// it numbers alerts before the hub does.
pub fn store_numbered(db: &Connection) -> Result<i64> {
    Ok(db.query_row(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='alerts'), 0)",
        [],
        |row| row.get(0),
    )?)
}

/// Have the alert numbered `number` wait for the hub to confirm its number.
pub fn await_confirmation(tx: &Write<'_>, number: i64) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO hub_unconfirmed_alerts(number) VALUES (?1)",
        [number],
    )?;
    Ok(())
}

/// Record that the hub confirmed `number`, which then waits no more.
pub fn confirm(tx: &Write<'_>, number: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_unconfirmed_alerts WHERE number=?1",
        [number],
    )?;
    Ok(())
}

/// Stop numbering from a hub's sequence, as once this machine neither
/// takes the hub role nor is a member of a hub.
pub fn forget(tx: &Write<'_>) -> Result<()> {
    tx.execute_batch(
        "DELETE FROM hub_alert_numbering; DELETE FROM hub_alert_numbering_spares;
        DELETE FROM hub_unconfirmed_alerts;",
    )?;
    Ok(())
}

/// Remember that an alert here took `number`. The highest number taken
/// only grows, so a number taken above it while the hub cannot be reached
/// passes every one taken before, however low the spares since.
fn took(tx: &Write<'_>, number: i64) -> Result<()> {
    raise(tx, |highest| highest.taken = highest.taken.max(number))
}

/// Apply `change` to the highest numbers this machine keeps of the hub's
/// sequence, while it keeps them.
fn raise(tx: &Write<'_>, change: impl FnOnce(&mut Highest)) -> Result<()> {
    let Some(mut highest) = highest(tx)? else {
        return Ok(());
    };
    change(&mut highest);
    tx.execute(
        "UPDATE hub_alert_numbering SET record=?1",
        [Json::<NumberingRecord>::new(highest)],
    )?;
    Ok(())
}

/// The highest numbers this machine keeps of the hub's sequence, none while
/// it takes no part in one.
fn highest(db: &Connection) -> Result<Option<Highest>> {
    let stored = db
        .query_row("SELECT record FROM hub_alert_numbering", [], |row| {
            row.get::<_, Json<NumberingRecord>>(0)
        })
        .optional()?;
    Ok(stored.map(Json::into_inner))
}

/// What this machine keeps of the hub's sequence.
struct Numbering {
    spares: Vec<i64>,
    taken: i64,
    seen: i64,
}

fn load(tx: &Connection) -> Result<Option<Numbering>> {
    let Some(Highest { taken, seen }) = highest(tx)? else {
        return Ok(None);
    };
    let spares = tx
        .prepare("SELECT number FROM hub_alert_numbering_spares ORDER BY number")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(Numbering {
        spares,
        taken,
        seen,
    }))
}

/// Take `spare` out of the spares, so a withdrawal before the next report
/// leaves it to no other alert soon after. Returns it.
fn used_spare(tx: &Write<'_>, spare: i64) -> Result<i64> {
    tx.execute(
        "DELETE FROM hub_alert_numbering_spares WHERE number=?1",
        [spare],
    )?;
    Ok(spare)
}

/// The smallest spare that no alert here holds, as one recorded before the
/// hub numbered this machine's alerts.
fn free_spare(tx: &Write<'_>, numbering: &Numbering) -> Result<Option<i64>> {
    let mut spares = numbering.spares.clone();
    spares.sort_unstable();
    for spare in spares {
        if !super::exists(tx, spare)? {
            return Ok(Some(spare));
        }
    }
    Ok(None)
}

/// The number above every one this machine took, holds, keeps as a spare
/// or saw another machine's alert take.
fn above_known(tx: &Connection, numbering: &Numbering) -> Result<i64> {
    let held: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) FROM alerts", [], |row| {
        row.get(0)
    })?;
    let spare = numbering.spares.iter().copied().max().unwrap_or(0);
    Ok([numbering.taken, numbering.seen, held, spare]
        .into_iter()
        .max()
        .unwrap_or(0)
        + 1)
}

#[cfg(test)]
mod tests;
