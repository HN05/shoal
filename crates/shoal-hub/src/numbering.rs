//! A machine numbers its spaces from the spares the hub keeps for it, so a new space never waits for the hub.
use anyhow::Result;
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
use shoal_store::{Key, State, Write};

use crate::{
    Hub, daemon::Daemon, daemon::Records, daemon::RenumberedWorktree, log, reports::LISTED_WAIT,
};

shoal_store::stored_record! {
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

struct Renumbered {
    id: SpaceId,
    name: SpaceName,
    from: SpaceNumber,
    to: SpaceNumber,
}

impl Hub {
    pub async fn take_numbering(&self, daemon: &dyn Daemon, numbering: Numbering) -> Result<()> {
        let repositories = numbering.repositories.clone();
        let records = self.records.clone();
        let (renumbered, reserved, worktrees) = (self.store)
            .write(move |tx| {
                keep_spares(tx, &numbering)?;
                let renumbered = renumber(tx, &*records, &numbering.renumbered)?;
                let reserved = renumber_reserved(tx, &*records, &numbering.reserved)?;
                let worktrees = records.worktrees().take_numbers(tx, &numbering.worktrees);
                Ok((renumbered, reserved, worktrees))
            })
            .await?;
        for space in renumbered {
            self.announce_renumbering(daemon, &space).await;
        }
        for moved in reserved {
            self.announce_reserved_renumbering(daemon, &moved).await;
        }
        for worktree in worktrees {
            self.announce_worktree_renumbering(daemon, &worktree).await;
        }
        let registrations = daemon.registrations();
        registrations.take_repository_numbers(repositories).await
    }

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

    async fn announce_worktree_renumbering(
        &self,
        daemon: &dyn Daemon,
        renumbered: &RenumberedWorktree,
    ) {
        let RenumberedWorktree { from, to, spaces } = renumbered;
        let message = format!(
            "Worktree w{from} is w{to} now, since every machine of the network gives a worktree the same number"
        );
        let kind = AlertKind::WorktreeRenumbered;
        self.notify(daemon, About::named(None), kind, message.clone())
            .await;
        for space in spaces.iter().filter(|space| !space.is_root()) {
            let told = daemon.messages().message(space, kind, message.clone());
            if let Err(error) = told.await {
                log!("hub: could not tell space {space} the new number of w{from}: {error:#}");
            }
        }
    }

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
        let told = daemon.messages().message(id, kind, message);
        if let Err(error) = told.await {
            log!("hub: could not tell space {id} its new number: {error:#}");
        }
    }

    pub async fn kept_number(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        number: SpaceNumber,
    ) -> Result<SpaceNumber> {
        self.number_settled_after(0, daemon, id, number).await
    }

    /// [`Self::kept_number`] of a space that opened again under its ID, which
    /// a report begun before then may still list.
    pub async fn reopened_number(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        number: SpaceNumber,
    ) -> Result<SpaceNumber> {
        (self.number_settled_after(self.reported.begun(), daemon, id, number)).await
    }

    async fn number_settled_after(
        &self,
        report: u64,
        daemon: &dyn Daemon,
        id: &SpaceId,
        number: SpaceNumber,
    ) -> Result<SpaceNumber> {
        let settled = self.settled_number(report, daemon, id, number);
        match tokio::time::timeout(LISTED_WAIT, settled).await {
            Ok(settled) => settled,
            Err(_) => Ok(self.number_here(id).await?.unwrap_or(number)),
        }
    }

    async fn settled_number(
        &self,
        report: u64,
        daemon: &dyn Daemon,
        id: &SpaceId,
        number: SpaceNumber,
    ) -> Result<SpaceNumber> {
        let Some(mut number) = self.number_here(id).await? else {
            return Ok(number);
        };
        // A space here may hold the number an answer gave this one, which
        // then waits for a later answer.
        while self.reaches_other_machines(daemon)
            && !self.reported.settled(id, number, report)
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

    async fn number_here(&self, id: &SpaceId) -> Result<Option<SpaceNumber>> {
        let (records, id) = (self.records.clone(), id.clone());
        let named = (self.store)
            .read(move |db| records.spaces().space_number(db, &id))
            .await?;
        Ok(named.map(|(_, number)| number))
    }

    pub async fn keep_imported_number(&self, id: &SpaceId, number: SpaceNumber) -> Result<()> {
        let id = id.clone();
        (self.store)
            .write(move |tx| {
                keep_imported(tx, &id, number);
                Ok(())
            })
            .await
    }

    pub(super) async fn forget_numbering_unless_joined(&self) -> Result<()> {
        self.forget_hub_unless_joined(|_| Ok(())).await
    }

    pub(super) async fn forget_hub_unless_joined(
        &self,
        change: impl FnOnce(&Write<'_>) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let records = self.records.clone();
        let forgot = (self.store)
            .write(move |tx| {
                change(tx)?;
                let forgot = forget_unless_joined(tx)?;
                if forgot {
                    records.worktrees().forget_numbers(tx);
                }
                Ok(forgot)
            })
            .await?;
        if forgot {
            self.notifications.forget_copies();
            self.shared_limits.forget_others();
        }
        Ok(())
    }
}

pub fn next(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    if let Some(kept) = take_kept(tx, id)? {
        return Ok(Some(kept));
    }
    let state = tx.state();
    if !numbered_by_hub(&state) {
        return Ok(None);
    }
    Ok(Some(
        free_spare(&state).unwrap_or_else(|| above_highest(&state)),
    ))
}

/// The hub may renumber a space holding any other number, as one taken
/// before its first answer or above the spares.
fn from_spares(state: &State, number: SpaceNumber) -> bool {
    let spare = Key::new(number.get().to_string());
    state.get::<SpareKind>(&spare).is_some()
}

fn numbered_by_hub(state: &State) -> bool {
    state
        .get::<HubNumberingKind>(&Key::new(NUMBERING))
        .is_some()
}

fn free_spare(state: &State) -> Option<SpaceNumber> {
    let spares = state.all::<SpareKind>().map(|spare| spare.number);
    let mut spares: Vec<SpaceNumber> = spares.collect();
    spares.sort_unstable();
    spares.into_iter().find(|spare| !held(state, *spare))
}

fn above_highest(state: &State) -> SpaceNumber {
    let requested = shoal_store::number_holds::held(state).max();
    let here = shoal_store::spaces::numbers_held(state).into_iter().max();
    let highest = requested.max(here);
    // A number spent on a pooled start counts as held here, since the
    // answer that tells this machine the hub took it may not have come.
    let spent = state.all::<SpentKind>().map(|spent| spent.number);
    let highest = highest.into_iter().chain(spent).max();
    SpaceNumber::new(highest.map_or(0, SpaceNumber::get) + 1)
}

fn keep_imported(tx: &Write<'_>, id: &SpaceId, number: SpaceNumber) {
    let kept = KeptNumber {
        space_id: id.clone(),
        number,
    };
    tx.put(&KeptNumberWriter::new(), kept);
}

fn take_kept(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    match remove_kept(tx, id) {
        Some(number) if !held(&tx.state(), number) => Ok(Some(number)),
        _ => Ok(None),
    }
}

fn remove_kept(tx: &Write<'_>, id: &SpaceId) -> Option<SpaceNumber> {
    let key = Key::new(id.as_str());
    let number = tx
        .state()
        .get::<KeptNumberKind>(&key)
        .map(|kept| kept.number)?;
    tx.remove(&KeptNumberWriter::new(), &key);
    Some(number)
}

/// The number is spent at once, so
/// no space here takes it while the pool's answer is on its way.
pub fn take_for_pool(tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    let number = next(tx, id)?;
    if let Some(number) = number {
        spend(tx, number)?;
    }
    Ok(number)
}

pub fn spend(tx: &Write<'_>, number: SpaceNumber) -> Result<()> {
    tx.remove(&SpareWriter::new(), &Key::new(number.get().to_string()));
    tx.put(&SpentWriter::new(), Spent { number });
    Ok(())
}

pub fn keep_spares(tx: &Write<'_>, numbering: &Numbering) -> Result<()> {
    replace_spares(tx, &numbering.spares);
    keep_spent(tx);
    Ok(())
}

fn replace_spares(tx: &Write<'_>, spares: &[SpaceNumber]) {
    tx.put(&HubNumberingWriter::new(), HubNumbering {});
    forget_spares(tx);
    for &number in spares {
        tx.put(&SpareWriter::new(), Spare { number });
    }
}

fn forget_spares(tx: &Write<'_>) {
    for spare in tx.state().all::<SpareKind>() {
        tx.remove(
            &SpareWriter::new(),
            &Key::new(spare.number.get().to_string()),
        );
    }
}

/// An answer that leaves one out proves nothing, since it may have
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
        if held(&tx.state(), *number) {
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

fn renumber_reserved(
    tx: &Write<'_>,
    records: &dyn Records,
    reserved: &[ReservedRenumbering],
) -> Result<Vec<ReservedRenumbering>> {
    let mut done = Vec::new();
    for moved in reserved {
        // As for a space, a number recorded here since the last report
        // keeps the reservation where it is until the hub gives another.
        if held(&tx.state(), moved.to) {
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

fn held(state: &State, number: SpaceNumber) -> bool {
    shoal_store::number_holds::holds(state, number)
        || shoal_store::spaces::holds_number(state, number)
}

pub fn forget_unless_joined(tx: &Write<'_>) -> Result<bool> {
    let joined = joined(&tx.state());
    if !joined {
        forget_numbering(tx)?;
        shoal_daemon_base::alerts::numbering::forget(tx);
    }
    Ok(!joined)
}

fn joined(state: &State) -> bool {
    crate::membership::load(state).is_some_and(|joined| !joined.revoked)
}

fn forget_numbering(tx: &Write<'_>) -> Result<()> {
    tx.remove(&HubNumberingWriter::new(), &Key::new(NUMBERING));
    forget_spares(tx);
    Ok(())
}

#[cfg(test)]
mod tests;
