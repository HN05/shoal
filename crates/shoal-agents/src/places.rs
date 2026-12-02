//! Where executions run in terminal hosts, as their wrappers report it, and
//! the places Shoal created for spaces, workspaces and chats alike, which it
//! closes with them.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::sessions::OriginExt;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::origins::StoredOrigin;
use shoal_store::records::Json;

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::SpacePlaces;
use shoal_core::sessions::Origin;
use shoal_core::sessions::PlaceOwnership;
use shoal_protocol::space_names::SpaceSelector;

/// Where an execution runs in a terminal host, as its wrapper reports it.
#[derive(Clone)]
pub struct ExecutionPlace {
    pub origin: Origin,
    /// It runs an agent, which takes over a place Shoal created for another
    /// space, as a relabelled zmx session does, so the earlier space's end
    /// leaves it open. A command such as a nested `shoal run` takes nothing.
    pub agent: bool,
}

/// The claim over `places`, as the daemon keys its records of places: by
/// host, server and ID.
pub fn place_claim<'a>(places: impl IntoIterator<Item = &'a Origin>) -> Wanted {
    let subjects = (places.into_iter())
        .map(|place| format!("{}\t{}\t{}", place.host, place.server(), place.id()));
    Wanted::exclusive(ClaimKind::Place, subjects)
}

/// Record `place` for `execution` of `workspace` in its registration, so
/// an agent that cannot take its place over never starts.
pub fn record_execution_place(
    tx: &Write<'_>,
    execution: &ExecutionId,
    workspace: &SpaceId,
    place: &ExecutionPlace,
) -> Result<()> {
    crate::executions::records::update(tx, execution, |record| {
        record.origin = Some(StoredOrigin::of(&place.origin));
    })?;
    if place.agent {
        take_over(tx, workspace, &place.origin)?;
    }
    Ok(())
}

/// Record `place`, where the chat `chat` runs, as the chat's: a place
/// Shoal created for another space passes to it, as to an agent that
/// starts there, and one Shoal opened for the chat is recorded as the
/// chat's own, as [`Manager::record_owned_place`] records a workspace's, so
/// the chat's removal closes either.
pub fn record_chat_place(db: &Write<'_>, chat: &SpaceId, place: &Origin) -> Result<()> {
    if place.owned && place.place.is_some() {
        insert_owned(db, chat, place)?;
    }
    take_over(db, chat, place)
}

/// Whether an agent of a space other than `space` is recorded at `place`,
/// which it took over even before a record or label of the place says so;
/// a nested command takes nothing.
pub fn runs_elsewhere(db: &Connection, place: &Origin, space: &SpaceId) -> Result<bool> {
    Ok((shoal_store::all_executions(db)?.iter())
        .filter(|execution| execution.space_id != *space && execution.agent.is_some())
        .any(|execution| {
            execution
                .origin
                .as_ref()
                .is_some_and(|at| same_place(at, place))
        }))
}

/// Whether an execution of any space, an agent or a command, is recorded at
/// `place`.
pub fn occupied(db: &Connection, place: &Origin) -> Result<bool> {
    Ok((shoal_store::all_executions(db)?.iter()).any(|execution| {
        execution
            .origin
            .as_ref()
            .is_some_and(|at| same_place(at, place))
    }))
}

/// Whether `origin` is `place`: of its host, under its ID, on its server,
/// as the daemon keys its records of places.
fn same_place(origin: &Origin, place: &Origin) -> bool {
    origin.host == place.host && origin.id() == place.id() && origin.server() == place.server()
}

/// Make `space` the owner of `place` when the daemon records it.
fn take_over(db: &Write<'_>, space: &SpaceId, place: &Origin) -> Result<()> {
    if let Some((_, origin)) = owner(db, place)? {
        put_owned(db, space, &origin)?;
    }
    Ok(())
}

impl Agents {
    /// Record `origin`, a place Shoal created for the workspace `selector`
    /// names, as owned by it. A place already recorded keeps its owner: only
    /// an agent's takeover or a chat moves it.
    pub async fn record_owned_place(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        mut origin: Origin,
    ) -> Result<()> {
        let id = daemon.spaces().space(selector).await?.id.clone();
        anyhow::ensure!(
            origin.place.is_some(),
            "a {} place needs its ID to be recorded",
            origin.host
        );
        origin.owned = true;
        // A record that replaces an earlier instance's waits for the
        // place's close.
        (self.claims)
            .write_unclaimed(place_claim([&origin]), move |db| {
                insert_owned(db, &id, &origin)
            })
            .await
    }

    /// Record `place`, which the started chat `chat` runs in, as the chat's,
    /// once no close claims it. Only a chat that started takes it, so a
    /// start that fails leaves the place as it found it.
    pub async fn take_chat_place(&self, chat: &SpaceId, place: Origin) -> Result<()> {
        let id = chat.to_owned();
        (self.claims)
            .write_unclaimed(place_claim([&place]), move |db| {
                record_chat_place(db, &id, &place)
            })
            .await
    }

    /// Claim `place`, so its ownership moves to no other space while a
    /// close reads it and closes the place.
    pub(crate) async fn claim_place(&self, place: &Origin) -> Result<Claim> {
        self.claims.take(place_claim([place])).await
    }

    /// Whether a running chat or an agent of a space other than `space` is
    /// recorded at `place`, which no removal of `space` closes.
    pub async fn place_runs_elsewhere(&self, place: &Origin, space: &SpaceId) -> Result<bool> {
        let (place, space) = (place.clone(), space.clone());
        self.store
            .read(move |db| runs_elsewhere(db, &place, &space))
            .await
    }

    /// Where the executions of the space `selector` names run, with their
    /// agents, the places Shoal created for it, a workspace's or a chat's,
    /// and whether a conversion moves its agent to its new place.
    pub async fn space_places(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpacePlaces> {
        let id = daemon.spaces().space(selector).await?.id.clone();
        let executions = self.space_executions(&id).await?;
        let agent_moves = self.agent_moves(daemon, &id).await?;
        let places = self.owned_places(Some(id)).await?;
        Ok(SpacePlaces {
            executions,
            places: places.into_iter().map(|(_, origin)| origin).collect(),
            agent_moves,
        })
    }

    /// Whether a conversion moves the agent of the space `id` to its new
    /// place: one that restarts it waits or moves it now, or the restore it
    /// queued has yet to run it.
    async fn agent_moves(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if daemon.conversions().moves_agent(id).await? {
            return Ok(true);
        }
        self.restores_moved_agent(id).await
    }

    /// The places Shoal created for `space`, or for every space, with the
    /// space each belongs to.
    pub async fn owned_places(&self, space: Option<SpaceId>) -> Result<Vec<(SpaceId, Origin)>> {
        self.store.read(move |db| owned(db, space.as_ref())).await
    }

    /// Whose `place` is for the space `selector` names: the record's owner
    /// when the daemon records it, otherwise the space's when its host
    /// labels it as the space's session.
    pub async fn place_ownership(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        place: &Origin,
    ) -> Result<PlaceOwnership> {
        let space = daemon.spaces().space(selector).await?;
        if let Some((owner, _)) = self.place_owner(place).await? {
            return Ok(if owner == space.id {
                PlaceOwnership::Space
            } else {
                PlaceOwnership::Elsewhere
            });
        }
        let labelled = self
            .labels_session(place.host, place.id(), &space.id)
            .await?;
        Ok(if labelled {
            PlaceOwnership::Space
        } else {
            PlaceOwnership::Unknown
        })
    }

    /// The record of `place`, with the space it names its owner.
    pub async fn place_owner(&self, place: &Origin) -> Result<Option<(SpaceId, Origin)>> {
        let place = place.clone();
        self.store.read(move |db| owner(db, &place)).await
    }

    /// Forget `place` once it is closed.
    pub async fn forget_owned_place(&self, place: Origin) -> Result<()> {
        self.store.write(move |db| forget_owned(db, &place)).await
    }
}

/// Forget the record of `place`, the instance it names: a later instance
/// under its ID keeps its own record.
fn forget_owned(db: &Write<'_>, place: &Origin) -> Result<()> {
    if owner(db, place)?.is_some_and(|(_, recorded)| recorded.instance == place.instance) {
        db.execute(
            "DELETE FROM owned_places WHERE origin_host=?1 AND server=?2 AND origin_place=?3",
            params![place.host, place.server(), place.id()],
        )?;
    }
    Ok(())
}

/// Record `origin` as owned by `space` unless that place is recorded
/// already. A record of an earlier instance under the same ID, which a host
/// that reuses IDs left, gives way to it.
fn insert_owned(db: &Write<'_>, space: &SpaceId, origin: &Origin) -> Result<()> {
    let replaces = |(_, recorded): (SpaceId, Origin)| {
        origin.instance.is_some() && recorded.instance != origin.instance
    };
    if owner(db, origin)?.is_none_or(replaces) {
        put_owned(db, space, origin)?;
    }
    Ok(())
}

/// Record `origin` as owned by `space`, in place of the record of its place.
pub(crate) fn put_owned(db: &Write<'_>, space: &SpaceId, origin: &Origin) -> Result<()> {
    let owned = StoredOwned {
        space: space.clone(),
        origin: StoredOrigin::of(origin),
    };
    db.execute(
        "INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(origin_host,server,origin_place) DO UPDATE SET record=excluded.record",
        params![
            origin.host,
            origin.server(),
            origin.id(),
            Json::<OwnedRecord>::new(owned)
        ],
    )?;
    Ok(())
}

/// The record of `place`, with the space it names its owner.
fn owner(db: &Connection, place: &Origin) -> Result<Option<(SpaceId, Origin)>> {
    let record = db
        .query_row(
            "SELECT record FROM owned_places
             WHERE origin_host=?1 AND server=?2 AND origin_place=?3",
            params![place.host, place.server(), place.id()],
            |row| row.get::<_, Json<OwnedRecord>>(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().owned()))
}

/// The places Shoal created for `space`, or for every space, with the space
/// each belongs to, in the order they were recorded.
pub fn owned(db: &Connection, space: Option<&SpaceId>) -> Result<Vec<(SpaceId, Origin)>> {
    let mut statement = db.prepare("SELECT record FROM owned_places ORDER BY rowid")?;
    let rows = statement.query_map([], |row| row.get::<_, Json<OwnedRecord>>(0))?;
    let owned = rows.map(|row| row.map(|record| record.into_inner().owned()));
    let owned = owned.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((owned.into_iter())
        .filter(|(owner, _)| space.is_none_or(|space| owner == space))
        .collect())
}

shoal_store::stored_record! {
    /// A place Shoal created, with the space it belongs to.
    pub OwnedRecord(StoredOwned) in owned_places.record;
    schema = crate::SCHEMA;
    samples = tests::owned();
}

/// What an owned place's row keeps beside its host, server and ID.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredOwned {
    space: SpaceId,
    origin: StoredOrigin,
}

impl StoredOwned {
    fn owned(self) -> (SpaceId, Origin) {
        (self.space, self.origin.origin())
    }
}

#[cfg(test)]
mod tests;
