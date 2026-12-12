//! How this machine numbers its spaces while it takes part in a hub: from
//! the spares the hub keeps for it, so a new space never waits for the hub.
use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::notifications::About;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::{
    hub::numbering::{Numbering, Renumbering, ReservedRenumbering},
    space_names::SpaceName,
};
use shoal_selectors::Selector;
use shoal_store::{Key, Read, State, Write};

use crate::{Hub, daemon::Daemon, daemon::Records, log, reports::LISTED_WAIT};

shoal_store::stored_record! {
    /// That this machine numbers its spaces from the hub's sequence.
    pub(crate) HubNumberingKind(HubNumbering) kind hub_numbering {
        fn key(_: &HubNumbering) -> Key {
            Key::new(NUMBERING)
        }
    }
    schema = crate::SCHEMA;
    writer = HubNumberingWriter;
    samples = vec![HubNumbering {}];
}

shoal_store::stored_record! {
    /// A spare number the hub keeps for this machine's new spaces.
    pub(crate) SpareKind(Spare) kind hub_numbering_spares {
        fn key(spare: &Spare) -> Key {
            Key::new(spare.number.get().to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = SpareWriter;
    samples = vec![Spare { number: SpaceNumber::new(4) }];
}

shoal_store::stored_record! {
    /// A number this machine spent on a space it sent to the hub's pool,
    /// which no space here takes.
    pub(crate) SpentKind(Spent) kind hub_numbering_spent {
        fn key(spent: &Spent) -> Key {
            Key::new(spent.number.get().to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = SpentWriter;
    samples = vec![Spent { number: SpaceNumber::new(9) }];
}

shoal_store::stored_record! {
    /// The number the hub keeps for a space this machine imports.
    pub(crate) KeptNumberKind(KeptNumber) kind hub_kept_numbers {
        fn key(kept: &KeptNumber) -> Key {
            Key::new(kept.space_id.as_str())
        }

        fn space(kept: &KeptNumber) -> Option<SpaceId> {
            Some(kept.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = KeptNumberWriter;
    samples = vec![KeptNumber {
        space_id: SpaceId::from("imported".to_owned()),
        number: SpaceNumber::new(7),
    }];
}

/// The key of the one record of [`HubNumberingKind`].
const NUMBERING: &str = "numbering";

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct HubNumbering {}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Spare {
    number: SpaceNumber,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Spent {
    number: SpaceNumber,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptNumber {
    space_id: SpaceId,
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
            "The issue proposals of a removed space are numbered {to}/apN now, not {from}/apN, since a space on another machine of the network held {from} first",
            to = Selector::from(to),
            from = Selector::from(from)
        );
        let kind = AlertKind::SpaceRenumbered;
        self.notify(daemon, About::named(None), kind, message).await;
    }

    /// Tell the user and the agent of `space` its new number.
    async fn announce_renumbering(&self, daemon: &dyn Daemon, space: &Renumbered) {
        let Renumbered { id, name, from, to } = space;
        let message = format!(
            "{name} is space {to} now, not {from}, which a space on another machine of the network held first; its threads and approval requests are {to}/tN and {to}/apN",
            to = Selector::from(to),
            from = Selector::from(from)
        );
        let kind = AlertKind::SpaceRenumbered;
        let about = About::space(name, id);
        self.notify(daemon, about, kind, message.clone()).await;
        let told = daemon.messages().message_next_turn(id, kind, message);
        if let Err(error) = told.await {
            log!("hub: could not tell space {id} its new number: {error:#}");
        }
    }

    /// The number this machine's space `id`, which took `number` here,
    /// keeps across the hub: the one it has once the hub answered a report
    /// of it without giving it another, or once [`LISTED_WAIT`] passes.
    /// `number` should the space be gone.
    pub async fn kept_number(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        number: SpaceNumber,
    ) -> Result<SpaceNumber> {
        let settled = self.settled_number(daemon, id, number);
        match tokio::time::timeout(LISTED_WAIT, settled).await {
            Ok(settled) => settled,
            Err(_) => Ok(self.number_here(id).await?.unwrap_or(number)),
        }
    }

    /// The number the space `id`, which took `number` here, has once it
    /// holds the one the hub keeps for it. A space here holding the number
    /// an answer gave it keeps it from taking it, so the space waits for a
    /// later answer.
    async fn settled_number(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        number: SpaceNumber,
    ) -> Result<SpaceNumber> {
        let Some(mut number) = self.number_here(id).await? else {
            return Ok(number);
        };
        while self.reaches_other_machines(daemon)
            && !self.reported.settled(id, number)
            && !from_spares(&self.store.state(), number)
        {
            let listed = self.listed(id).await;
            let Some(now) = self.number_here(id).await? else {
                break;
            };
            number = now;
            if !listed {
                break;
            }
        }
        Ok(number)
    }

    /// The number the space `id` has here, if it is here.
    async fn number_here(&self, id: &SpaceId) -> Result<Option<SpaceNumber>> {
        let (records, id) = (self.records.clone(), id.clone());
        let named = (self.store)
            .read(move |db| records.spaces().space_number(db, &id))
            .await?;
        Ok(named.map(|(_, number)| number))
    }

    /// Keep `number`, which the hub keeps for the space `id` this machine
    /// imports, for when the import records the space here.
    pub async fn keep_imported_number(&self, id: &SpaceId, number: SpaceNumber) -> Result<()> {
        let id = id.clone();
        (self.store)
            .write(move |tx| {
                keep_imported(tx, &id, number);
                Ok(())
            })
            .await
    }

    /// Give new spaces the smallest number free here again, and forget the
    /// other machines' alerts, once this machine neither takes the hub role
    /// nor is a member of a hub.
    pub(super) async fn forget_numbering_unless_joined(&self) -> Result<()> {
        self.forget_hub_unless_joined(|_| Ok(())).await
    }

    /// Make `change` to this machine's membership, then stop numbering from
    /// a hub's sequence and forget the other machines' alerts and upstream
    /// limits unless it is still a member of a hub.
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
            self.shared_limits.forget_others();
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
    let read = tx.read();
    if !numbered_by_hub(read.state()) {
        return Ok(None);
    }
    match free_spare(&read)? {
        Some(spare) => Ok(Some(spare)),
        None => above_highest(&read).map(Some),
    }
}

/// Whether `number` is one of the spares the hub keeps for this machine,
/// which the hub gives a space here that takes it. It may give a space
/// here that holds any other number another, as before its first answer
/// or above the spares.
fn from_spares(state: &State, number: SpaceNumber) -> bool {
    let spare = Key::new(number.get().to_string());
    state.get::<SpareKind>(&spare).is_some()
}

fn numbered_by_hub(state: &State) -> bool {
    state
        .get::<HubNumberingKind>(&Key::new(NUMBERING))
        .is_some()
}

/// The smallest spare the hub keeps for this machine that no space here
/// holds.
fn free_spare(read: &Read<'_>) -> Result<Option<SpaceNumber>> {
    let spares = read.state().all::<SpareKind>().map(|spare| spare.number);
    let mut spares: Vec<SpaceNumber> = spares.collect();
    spares.sort_unstable();
    for spare in spares {
        if !held(read, spare)? {
            return Ok(Some(spare));
        }
    }
    Ok(None)
}

/// The number above the highest any space here holds.
fn above_highest(read: &Read<'_>) -> Result<SpaceNumber> {
    let highest: Option<SpaceNumber> =
        read.query_row("SELECT MAX(number) FROM space_numbers", [], |row| {
            row.get(0)
        })?;
    // A number spent on a pooled start counts as held here, since the
    // answer that tells this machine the hub took it may not have come.
    let spent = read.state().all::<SpentKind>().map(|spent| spent.number);
    let highest = highest.into_iter().chain(spent).max();
    Ok(SpaceNumber::new(highest.map_or(0, SpaceNumber::get) + 1))
}

/// Keep `number` for the imported space `id`.
fn keep_imported(tx: &Write<'_>, id: &SpaceId, number: SpaceNumber) {
    let kept = KeptNumber {
        space_id: id.clone(),
        number,
    };
    tx.put(&KeptNumberWriter::new(), kept);
}

/// The number the hub keeps for the imported space `id`, which this
/// spends, unless a space here holds it.
fn take_kept(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    match remove_kept(tx, id) {
        Some(number) if !held(tx, number)? => Ok(Some(number)),
        _ => Ok(None),
    }
}

/// Remove the number kept for the space `id`, returning it.
fn remove_kept(tx: &Write<'_>, id: &SpaceId) -> Option<SpaceNumber> {
    let key = Key::new(id.as_str());
    let number = tx
        .state()
        .get::<KeptNumberKind>(&key)
        .map(|kept| kept.number)?;
    tx.remove(&KeptNumberWriter::new(), &key);
    Some(number)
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
    tx.remove(&SpareWriter::new(), &Key::new(number.get().to_string()));
    tx.put(&SpentWriter::new(), Spent { number });
    Ok(())
}

/// Keep the spares `numbering` brings as those new spaces here take.
pub fn keep_spares(tx: &Write<'_>, numbering: &Numbering) -> Result<()> {
    replace_spares(tx, &numbering.spares);
    keep_spent(tx);
    Ok(())
}

/// Number new spaces from the hub's sequence, from `spares` in place of
/// any spares kept before.
fn replace_spares(tx: &Write<'_>, spares: &[SpaceNumber]) {
    tx.put(&HubNumberingWriter::new(), HubNumbering {});
    forget_spares(tx);
    for &number in spares {
        tx.put(&SpareWriter::new(), Spare { number });
    }
}

/// Drop every spare the hub keeps for this machine.
fn forget_spares(tx: &Write<'_>) {
    for spare in tx.state().all::<SpareKind>() {
        tx.remove(
            &SpareWriter::new(),
            &Key::new(spare.number.get().to_string()),
        );
    }
}

/// Keep the numbers spent on pooled starts out of the spares an answer
/// brings. An answer that leaves one out proves nothing, since it may have
/// been written before the pool took it, or the number came from above
/// the spares, so a spent number stays spent.
fn keep_spent(tx: &Write<'_>) {
    for spent in tx.state().all::<SpentKind>() {
        tx.remove(
            &SpareWriter::new(),
            &Key::new(spent.number.get().to_string()),
        );
    }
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
        let Some((name, from)) = records.spaces().space_number(&tx.read(), space)? else {
            continue;
        };
        if from == *number {
            continue;
        }
        // The hub gives no number this machine reports it holds, so a space
        // recorded here since its last report holds this one.
        if held(tx, *number)? {
            log!(
                "hub: space {space} keeps {from} while a space here holds {number}",
                from = Selector::from(from),
                number = Selector::from(number)
            );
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
                Selector::from(moved.from),
                Selector::from(moved.to)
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
    let joined = joined(&tx.state());
    if !joined {
        forget_numbering(tx)?;
        shoal_daemon_base::alerts::numbering::forget(tx);
    }
    Ok(!joined)
}

/// Whether this machine is an unrevoked member of a hub.
fn joined(state: &State) -> bool {
    crate::membership::load(state).is_some_and(|joined| !joined.revoked)
}

/// Stop numbering spaces from a hub's sequence, dropping its spares.
fn forget_numbering(tx: &Write<'_>) -> Result<()> {
    tx.remove(&HubNumberingWriter::new(), &Key::new(NUMBERING));
    forget_spares(tx);
    Ok(())
}

#[cfg(test)]
mod tests;
