//! Where executions run in terminal hosts, as their wrappers report it, and
//! the places Shoal created for spaces, workspaces and chats alike, which it
//! closes with them.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_core::sessions::OriginExt;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::origins::{OriginColumns, origin};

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
    let origin = OriginColumns::of(&place.origin);
    tx.execute(
        "UPDATE executions SET origin_host=?2,origin_place=?3,origin_instance=?4,origin=?5
         WHERE id=?1",
        params![
            execution,
            origin.host,
            origin.place,
            origin.instance,
            origin.origin
        ],
    )?;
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
    let mut statement = db.prepare(
        "SELECT origin_host,origin_place,origin_instance,origin FROM executions
         WHERE space_id IS NOT ?1 AND agent IS NOT NULL AND origin_host=?2 AND origin_place=?3",
    )?;
    let origins = statement.query_map(params![space, place.host, place.id()], origin)?;
    on_server_of(origins, place)
}

/// Whether an execution of any space, an agent or a command, is recorded at
/// `place`.
pub fn occupied(db: &Connection, place: &Origin) -> Result<bool> {
    let mut statement = db.prepare(
        "SELECT origin_host,origin_place,origin_instance,origin FROM executions
         WHERE origin_host=?1 AND origin_place=?2",
    )?;
    let origins = statement.query_map(params![place.host, place.id()], origin)?;
    on_server_of(origins, place)
}

/// Whether any of `origins`, places of `place`'s host under its ID as
/// executions record them, is on `place`'s server.
fn on_server_of(
    origins: impl Iterator<Item = rusqlite::Result<Option<Origin>>>,
    place: &Origin,
) -> Result<bool> {
    for origin in origins {
        if origin?.is_some_and(|origin| origin.server() == place.server()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Make `space` the owner of `place` when the daemon records it.
fn take_over(db: &Write<'_>, space: &SpaceId, place: &Origin) -> Result<()> {
    db.execute(
        "UPDATE owned_places SET space_id=?1
         WHERE origin_host=?2 AND server=?3 AND origin_place=?4",
        params![space, place.host, place.server(), place.id()],
    )?;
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
        let (host, server, place) = (place.host, place.server(), place.id().to_owned());
        self.store
            .read(move |db| {
                Ok(db
                    .query_row(
                        &format!(
                            "SELECT {OWNED_COLUMNS} FROM owned_places
                             WHERE origin_host=?1 AND server=?2 AND origin_place=?3"
                        ),
                        params![host, server, place],
                        owned_place,
                    )
                    .optional()?)
            })
            .await
    }

    /// Forget `place` once it is closed.
    pub async fn forget_owned_place(&self, place: Origin) -> Result<()> {
        self.store.write(move |db| forget_owned(db, &place)).await
    }
}

/// Forget the record of `place`, the instance it names: a later instance
/// under its ID keeps its own record.
fn forget_owned(db: &Write<'_>, place: &Origin) -> Result<()> {
    db.execute(
        "DELETE FROM owned_places WHERE origin_host=?1 AND server=?2 AND origin_place=?3
         AND origin_instance IS ?4",
        params![place.host, place.server(), place.id(), place.instance],
    )?;
    Ok(())
}

/// Record `origin` as owned by `space` unless that place is recorded
/// already. A record of an earlier instance under the same ID, which a host
/// that reuses IDs left, gives way to it.
fn insert_owned(db: &Write<'_>, space: &SpaceId, origin: &Origin) -> Result<()> {
    let server = origin.server();
    let columns = OriginColumns::of(origin);
    db.execute(
        "INSERT INTO owned_places(origin_host,server,origin_place,origin_instance,space_id,origin)
         VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(origin_host,server,origin_place) DO UPDATE
         SET space_id=excluded.space_id, origin_instance=excluded.origin_instance,
             origin=excluded.origin
         WHERE excluded.origin_instance IS NOT NULL
           AND excluded.origin_instance IS NOT owned_places.origin_instance",
        params![
            columns.host,
            server,
            origin.id(),
            columns.instance,
            space,
            columns.origin
        ],
    )?;
    Ok(())
}

pub fn owned(db: &Connection, space: Option<&SpaceId>) -> Result<Vec<(SpaceId, Origin)>> {
    let mut statement = db.prepare(&format!(
        "SELECT {OWNED_COLUMNS} FROM owned_places WHERE ?1 IS NULL OR space_id=?1 ORDER BY rowid"
    ))?;
    let rows = statement.query_map([space], owned_place)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The columns [`owned_place`] reads.
const OWNED_COLUMNS: &str = "space_id,origin_host,origin_place,origin_instance,origin";

/// The place an owned place's `row` records, with its owner.
fn owned_place(row: &rusqlite::Row<'_>) -> rusqlite::Result<(SpaceId, Origin)> {
    let origin = origin(row)?.ok_or_else(|| {
        let index = row.as_ref().column_index("origin").unwrap_or_default();
        rusqlite::Error::InvalidColumnType(index, "origin".into(), rusqlite::types::Type::Null)
    })?;
    Ok((row.get("space_id")?, origin))
}

#[cfg(test)]
mod tests;
