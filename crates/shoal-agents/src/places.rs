use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sessions::HostName;
use shoal_store::origins::StoredOrigin;
use shoal_store::{Key, State, Write};
use shoal_terminal::sessions::OriginExt;

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{AgentMove, SpacePlaces};
use shoal_protocol::space_names::SpaceSelector;
use shoal_terminal::sessions::Origin;
use shoal_terminal::sessions::PlaceOwnership;

#[derive(Clone)]
pub struct ExecutionPlace {
    pub origin: Origin,
    /// An agent takes over a place Shoal created for another space, as a
    /// relabelled zmx session does, so the earlier space's end leaves it open.
    /// A command such as a nested `shoal run` takes nothing.
    pub agent: bool,
}

/// The daemon keys its records of places by host, server and ID.
pub fn place_claim<'a>(places: impl IntoIterator<Item = &'a Origin>) -> Wanted {
    let subjects = (places.into_iter())
        .map(|place| format!("{}\t{}\t{}", place.host, place.server(), place.id()));
    Wanted::exclusive(ClaimKind::Place, subjects)
}

/// Part of the registration, so an agent that cannot take its place over never
/// starts.
pub fn record_execution_place(
    tx: &Write<'_>,
    execution: &ExecutionId,
    workspace: &SpaceId,
    place: &ExecutionPlace,
) -> Result<()> {
    crate::executions::records::update(tx, execution, |record| {
        record.origin = Some(StoredOrigin::of(&place.origin));
    });
    if place.agent {
        take_over(tx, workspace, &place.origin);
    }
    Ok(())
}

/// A place Shoal created for another space passes to the chat, so the chat's
/// removal closes it.
pub fn record_chat_place(db: &Write<'_>, chat: &SpaceId, place: &Origin) -> Result<()> {
    if place.owned && place.place.is_some() {
        insert_owned(db, chat, place);
    }
    take_over(db, chat, place);
    Ok(())
}

/// An agent took the place over even before a record or label of the place says
/// so.
pub fn runs_elsewhere(state: &State, place: &Origin, space: &SpaceId) -> Result<bool> {
    Ok((shoal_store::all_executions(state)?.iter())
        .filter(|execution| execution.space_id != *space && execution.agent.is_some())
        .any(|execution| {
            execution
                .origin
                .as_ref()
                .is_some_and(|at| same_place(at, place))
        }))
}

pub fn occupied(state: &State, place: &Origin) -> Result<bool> {
    Ok(
        (shoal_store::all_executions(state)?.iter()).any(|execution| {
            execution
                .origin
                .as_ref()
                .is_some_and(|at| same_place(at, place))
        }),
    )
}

fn same_place(origin: &Origin, place: &Origin) -> bool {
    origin.host == place.host && origin.id() == place.id() && origin.server() == place.server()
}

fn take_over(tx: &Write<'_>, space: &SpaceId, place: &Origin) {
    if let Some((_, origin)) = owner(&tx.state(), place) {
        put_owned(tx, space, &origin);
    }
}

impl Agents {
    /// A place already recorded keeps its owner: only an agent's takeover or a
    /// chat moves it.
    pub async fn record_owned_place(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        mut origin: Origin,
    ) -> Result<()> {
        let id = daemon.spaces().select_space_id(selector).await?;
        anyhow::ensure!(
            origin.place.is_some(),
            "a {} place needs its ID to be recorded",
            origin.host
        );
        origin.owned = true;
        // A record that replaces an earlier instance's waits for the
        // place's close.
        (self.claims)
            .write_unclaimed(place_claim([&origin]), move |tx| {
                insert_owned(tx, &id, &origin);
                Ok(())
            })
            .await
    }

    /// Only a chat that started takes it, so a start that fails leaves the
    /// place as it found it.
    pub async fn take_chat_place(&self, chat: &SpaceId, place: Origin) -> Result<()> {
        let id = chat.to_owned();
        (self.claims)
            .write_unclaimed(place_claim([&place]), move |db| {
                record_chat_place(db, &id, &place)
            })
            .await
    }

    pub(crate) async fn claim_place(&self, place: &Origin) -> Result<Claim> {
        self.claims.take(place_claim([place])).await
    }

    pub async fn place_runs_elsewhere(&self, place: &Origin, space: &SpaceId) -> Result<bool> {
        let (place, space) = (place.clone(), space.clone());
        runs_elsewhere(&self.store.state(), &place, &space)
    }

    pub async fn space_places(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpacePlaces> {
        let id = daemon.spaces().select_space_id(selector).await?;
        let executions = self.space_executions(&id).await?;
        let agent_move = self.agent_move(daemon, &id).await?;
        let places = self.owned_places(Some(id)).await?;
        Ok(SpacePlaces {
            executions,
            places: places.into_iter().map(|(_, origin)| origin).collect(),
            agent_move,
        })
    }

    /// A conversion counts until the restore it queued runs the agent.
    async fn agent_move(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<AgentMove> {
        let moving = self.records.spaces().moving_spaces(&self.store.state());
        if moving.contains(id) {
            return Ok(AgentMove::Away);
        }
        if daemon.conversions().moves_agent(id).await? || self.restores_moved_agent(id).await? {
            return Ok(AgentMove::Conversion);
        }
        Ok(AgentMove::None)
    }

    pub async fn owned_places(&self, space: Option<SpaceId>) -> Result<Vec<(SpaceId, Origin)>> {
        Ok(owned(&self.store.state(), space.as_ref()))
    }

    /// Where the daemon records no owner, the label its host gives the session
    /// decides.
    pub async fn place_ownership(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        place: &Origin,
    ) -> Result<PlaceOwnership> {
        let id = daemon.spaces().select_space_id(selector).await?;
        if let Some((owner, _)) = self.place_owner(place).await? {
            return Ok(if owner == id {
                PlaceOwnership::Space
            } else {
                PlaceOwnership::Elsewhere
            });
        }
        let labelled = self.labels_session(place.host, place.id(), &id).await?;
        Ok(if labelled {
            PlaceOwnership::Space
        } else {
            PlaceOwnership::Unknown
        })
    }

    pub async fn place_owner(&self, place: &Origin) -> Result<Option<(SpaceId, Origin)>> {
        Ok(owner(&self.store.state(), place))
    }

    pub async fn forget_owned_place(&self, place: Origin) -> Result<()> {
        self.store
            .write(move |tx| {
                forget_owned(tx, &place);
                Ok(())
            })
            .await
    }
}

/// A later instance under its ID keeps its own record.
fn forget_owned(tx: &Write<'_>, place: &Origin) {
    let recorded = owner(&tx.state(), place);
    if recorded.is_some_and(|(_, recorded)| recorded.instance == place.instance) {
        tx.remove(&OwnedWriter::new(), &place_key(place));
    }
}

/// A record of an earlier instance under the same ID, which a host that reuses
/// IDs left, gives way to it.
fn insert_owned(tx: &Write<'_>, space: &SpaceId, origin: &Origin) {
    let replaces = |(_, recorded): (SpaceId, Origin)| {
        origin.instance.is_some() && recorded.instance != origin.instance
    };
    if owner(&tx.state(), origin).is_none_or(replaces) {
        put_owned(tx, space, origin);
    }
}

pub(crate) fn put_owned(tx: &Write<'_>, space: &SpaceId, origin: &Origin) {
    let owned = StoredOwned {
        origin_host: origin.host,
        server: origin.server(),
        origin_place: origin.id().to_owned(),
        space: space.clone(),
        origin: StoredOrigin::of(origin),
    };
    tx.put(&OwnedWriter::new(), owned);
}

fn place_key(place: &Origin) -> Key {
    let host = place.host.to_string();
    Key::of(&[&host, &place.server(), place.id()])
}

fn owner(state: &State, place: &Origin) -> Option<(SpaceId, Origin)> {
    (state.get::<OwnedKind>(&place_key(place))).map(StoredOwned::owned)
}

pub fn owned(state: &State, space: Option<&SpaceId>) -> Vec<(SpaceId, Origin)> {
    (state.all::<OwnedKind>())
        .filter(|owned| space.is_none_or(|space| owned.space == *space))
        .map(StoredOwned::owned)
        .collect()
}

shoal_store::stored_record! {
    /// Outlives the space until the place is closed.
    pub(crate) OwnedKind(StoredOwned) kind owned_places {
        fn key(owned: &StoredOwned) -> Key {
            let host = owned.origin_host.to_string();
            Key::of(&[&host, &owned.server, &owned.origin_place])
        }
    }
    schema = crate::SCHEMA;
    writer = OwnedWriter;
    samples = tests::owned();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredOwned {
    origin_host: HostName,
    server: String,
    origin_place: String,
    space: SpaceId,
    origin: StoredOrigin,
}

impl StoredOwned {
    fn owned(&self) -> (SpaceId, Origin) {
        (self.space.clone(), self.origin.clone().origin())
    }
}

#[cfg(test)]
mod tests;
