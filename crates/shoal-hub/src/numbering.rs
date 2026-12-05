//! How this machine numbers its spaces while it takes part in a hub: from
//! the spares the hub keeps for it, so a new space never waits for the hub.
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::{OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::notifications::About;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::{
    hub::numbering::{Numbering, Renumbering, ReservedRenumbering},
    space_names::SpaceName,
};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::{Hub, daemon::Daemon, daemon::Records, log};

shoal_store::stored_record! {
    /// The number the hub keeps for a space this machine imports.
    KeptNumberRecord(KeptNumber) in hub_kept_numbers.record;
    schema = crate::SCHEMA;
    samples = vec![KeptNumber { number: SpaceNumber::new(7) }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct KeptNumber {
    number: SpaceNumber,
}

/// A space here that took the number the hub gave it.
struct Renumbered {
    id: SpaceId,
    name: SpaceName,
    from: SpaceNumber,
    to: SpaceNumber,
}

impl Hub {
    /// Number this machine's spaces and repositories, and what holds a
    /// number without a space, as `numbering`, which the hub answered a
    /// report with, says.
    /// Tells the user and the agent of each space it renumbers, and the
    /// user of each number it moves without a space.
    pub async fn take_numbering(&self, daemon: &dyn Daemon, numbering: Numbering) -> Result<()> {
        let repositories = numbering.repositories.clone();
        let records = self.records.clone();
        let (renumbered, reserved) = (self.store)
            .write(move |tx| {
                keep_spares(tx, &numbering)?;
                let renumbered = renumber(tx, &*records, &numbering.renumbered)?;
                let reserved = renumber_reserved(tx, &*records, &numbering.reserved)?;
                Ok((renumbered, reserved))
            })
            .await?;
        for space in renumbered {
            self.announce_renumbering(daemon, &space).await;
        }
        for moved in reserved {
            self.announce_reserved_renumbering(daemon, &moved).await;
        }
        let registrations = daemon.registrations();
        registrations.take_repository_numbers(repositories).await
    }

    /// Tell the user that a removed space's issue proposals take the number
    /// `to` of `moved` instead of its `from`.
    async fn announce_reserved_renumbering(
        &self,
        daemon: &dyn Daemon,
        moved: &ReservedRenumbering,
    ) {
        let ReservedRenumbering { from, to } = moved;
        let message = format!(
            "The issue proposals of a removed space are numbered {to}.N now, not {from}.N, since a space on another machine of the hub held {from} first"
        );
        let kind = AlertKind::SpaceRenumbered;
        self.notify(daemon, About::named(None), kind, message).await;
    }

    /// Tell the user and the agent of `space` its new number.
    async fn announce_renumbering(&self, daemon: &dyn Daemon, space: &Renumbered) {
        let Renumbered { id, name, from, to } = space;
        let message = format!(
            "{name} is space {to} now, not {from}, which a space on another machine of the hub held first; its threads and approval requests are numbered {to}.N"
        );
        let kind = AlertKind::SpaceRenumbered;
        let about = About::space(name, id);
        self.notify(daemon, about, kind, message.clone()).await;
        let told = daemon.messages().message_next_turn(id, kind, message);
        if let Err(error) = told.await {
            log!("hub: could not tell space {id} its new number: {error:#}");
        }
    }

    /// Keep `number`, which the hub keeps for the space `id` this machine
    /// imports, for when the import records the space here.
    pub async fn keep_imported_number(&self, id: &SpaceId, number: SpaceNumber) -> Result<()> {
        let id = id.clone();
        (self.store)
            .write(move |tx| keep_imported(tx, &id, number))
            .await
    }

    /// Give new spaces the smallest number free here again, and forget the
    /// other machines' alerts, once this machine neither takes the hub role
    /// nor is a member of a hub.
    pub(super) async fn forget_numbering_unless_joined(&self) -> Result<()> {
        self.forget_hub_unless_joined(|_| Ok(())).await
    }

    /// Make `change` to this machine's membership, then stop numbering from
    /// a hub's sequence and forget the other machines' alerts unless it is
    /// still a member of a hub.
    pub(super) async fn forget_hub_unless_joined(
        &self,
        change: impl FnOnce(&Write<'_>) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let forgot = (self.store)
            .write(move |tx| {
                change(tx)?;
                forget_unless_joined(tx)
            })
            .await?;
        if forgot {
            self.notifications.forget_copies();
        }
        Ok(())
    }
}

/// The number the new space `id` takes here from the hub's sequence: the
/// one it keeps as an import while no space here holds it, else the next
/// one; none while this machine takes no part in a hub's sequence, where it
/// takes the smallest free.
pub fn next(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    if let Some(kept) = take_kept(tx, id)? {
        return Ok(Some(kept));
    }
    if !numbered_by_hub(tx)? {
        return Ok(None);
    }
    match free_spare(tx)? {
        Some(spare) => Ok(Some(spare)),
        None => above_highest(tx).map(Some),
    }
}

fn numbered_by_hub(tx: &Connection) -> Result<bool> {
    Ok(
        tx.query_row("SELECT EXISTS(SELECT 1 FROM hub_numbering)", [], |row| {
            row.get(0)
        })?,
    )
}

/// The smallest spare the hub keeps for this machine that no space here
/// holds.
fn free_spare(tx: &Connection) -> Result<Option<SpaceNumber>> {
    Ok(tx.query_row(
        "SELECT MIN(number) FROM hub_numbering_spares
            WHERE number NOT IN (SELECT number FROM space_numbers)",
        [],
        |row| row.get(0),
    )?)
}

/// The number above the highest any space here holds.
fn above_highest(tx: &Connection) -> Result<SpaceNumber> {
    // A number spent on a pooled start counts as held here, since the
    // answer that tells this machine the hub took it may not have come.
    Ok(tx.query_row(
        "SELECT COALESCE(MAX(number), 0) + 1 FROM
            (SELECT number FROM space_numbers UNION ALL SELECT number FROM hub_numbering_spent)",
        [],
        |row| row.get(0),
    )?)
}

/// Keep `number` for the imported space `id`.
fn keep_imported(tx: &Write<'_>, id: &SpaceId, number: SpaceNumber) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO hub_kept_numbers(space_id, record) VALUES (?1,?2)",
        params![id, Json::<KeptNumberRecord>::new(KeptNumber { number })],
    )?;
    Ok(())
}

/// The number the hub keeps for the imported space `id`, which this
/// spends, unless a space here holds it.
fn take_kept(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    match remove_kept(tx, id)? {
        Some(number) if !held(tx, number)? => Ok(Some(number)),
        _ => Ok(None),
    }
}

/// Remove the number kept for the space `id`, returning it.
fn remove_kept(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    let kept: Option<Json<KeptNumberRecord>> = tx
        .query_row(
            "DELETE FROM hub_kept_numbers WHERE space_id=?1 RETURNING record",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(kept.map(|kept| kept.into_inner().number))
}

/// The number of the space `id`, which this machine sends to the hub's
/// pool, taken from its spares as [`next`] gives it and spent at once, so
/// no space here takes it while the pool's answer is on its way.
pub fn take_for_pool(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    let number = next(tx, id)?;
    if let Some(number) = number {
        spend(tx, number)?;
    }
    Ok(number)
}

/// Spend `number`, which the hub keeps for a space this machine sent to
/// its pool, so no space here takes it.
pub fn spend(tx: &Write<'_>, number: SpaceNumber) -> Result<()> {
    tx.execute("DELETE FROM hub_numbering_spares WHERE number=?1", [number])?;
    tx.execute(
        "INSERT OR IGNORE INTO hub_numbering_spent(number) VALUES (?1)",
        [number],
    )?;
    Ok(())
}

/// Keep the spares `numbering` brings as those new spaces here take.
pub fn keep_spares(tx: &Write<'_>, numbering: &Numbering) -> Result<()> {
    replace_spares(tx, &numbering.spares)?;
    keep_spent(tx)
}

/// Number new spaces from the hub's sequence, from `spares` in place of
/// any spares kept before.
fn replace_spares(tx: &Write<'_>, spares: &[SpaceNumber]) -> Result<()> {
    tx.execute_batch(
        "INSERT OR IGNORE INTO hub_numbering(id) VALUES (1);
        DELETE FROM hub_numbering_spares;",
    )?;
    let mut insert =
        tx.prepare("INSERT OR IGNORE INTO hub_numbering_spares(number) VALUES (?1)")?;
    for spare in spares {
        insert.execute([spare])?;
    }
    Ok(())
}

/// Keep the numbers spent on pooled starts out of the spares an answer
/// brings. An answer that leaves one out proves nothing, since it may have
/// been written before the pool took it, or the number came from above
/// the spares, so a spent number stays spent.
fn keep_spent(tx: &Write<'_>) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_numbering_spares
            WHERE number IN (SELECT number FROM hub_numbering_spent)",
        [],
    )?;
    Ok(())
}

/// Give each space `renumbered` names the number the hub gave it, with
/// its threads and approval requests, unless this machine holds that
/// number, and return those it renumbered.
fn renumber(
    tx: &Write<'_>,
    records: &dyn Records,
    renumbered: &[Renumbering],
) -> Result<Vec<Renumbered>> {
    let mut done = Vec::new();
    for Renumbering { space, number } in renumbered {
        let Some((name, from)) = records.spaces().space_number(tx, space)? else {
            continue;
        };
        if from == *number {
            continue;
        }
        // The hub gives no number this machine reports it holds, so a space
        // recorded here since its last report holds this one.
        if held(tx, *number)? {
            log!("hub: space {space} keeps {from} while a space here holds {number}");
            continue;
        }
        records.spaces().renumber_space(tx, space, from, *number)?;
        done.push(Renumbered {
            id: space.clone(),
            name,
            from,
            to: *number,
        });
    }
    Ok(done)
}

/// Give what holds each number `reserved` names without a space here the
/// new number, unless this machine holds that number, and return those it
/// moved.
fn renumber_reserved(
    tx: &Write<'_>,
    records: &dyn Records,
    reserved: &[ReservedRenumbering],
) -> Result<Vec<ReservedRenumbering>> {
    let mut done = Vec::new();
    for moved in reserved {
        // As for a space, a number recorded here since the last report
        // keeps the reservation where it is until the hub gives another.
        if held(tx, moved.to)? {
            log!(
                "hub: {} stays reserved while {} is held here",
                moved.from,
                moved.to
            );
            continue;
        }
        // The proposals may have been decided since the report.
        if records
            .spaces()
            .renumber_reserved(tx, moved.from, moved.to)?
        {
            done.push(moved.clone());
        }
    }
    Ok(done)
}

/// Whether a space here, or a request that outlives its space, holds
/// `number`.
fn held(tx: &Connection, number: SpaceNumber) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM space_numbers WHERE number=?1)",
        [number],
        |row| row.get(0),
    )?)
}

/// Stop numbering spaces and alerts from a hub's sequence, unless this
/// machine is an unrevoked member of a hub. This applies once it leaves a
/// hub or gives up the hub role. Returns whether it stopped.
pub fn forget_unless_joined(tx: &Write<'_>) -> Result<bool> {
    let joined = joined(tx)?;
    if !joined {
        forget_numbering(tx)?;
        shoal_daemon_base::alerts::numbering::forget(tx)?;
    }
    Ok(!joined)
}

/// Whether this machine is an unrevoked member of a hub.
fn joined(tx: &Connection) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_membership WHERE revoked=0)",
        [],
        |row| row.get(0),
    )?)
}

/// Stop numbering spaces from a hub's sequence, dropping its spares.
fn forget_numbering(tx: &Write<'_>) -> Result<()> {
    tx.execute_batch("DELETE FROM hub_numbering; DELETE FROM hub_numbering_spares;")?;
    Ok(())
}

#[cfg(test)]
mod tests;
