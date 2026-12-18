//! Coordination between spaces and the user, as
//! `docs/design/coordination.md` and `docs/design/permissions.md` describe
//! it.
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::operations::Operations;
use std::sync::Arc;

use anyhow::Result;
use shoal_core::{config, refusal, repository};
use shoal_daemon_base::{
    config_state::ConfigState, events, gates::Gates, log, notifications,
    notifications::Notifications, signals::Signals,
};
use shoal_forge_types as forge;
use shoal_git as git;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model, protocol, state, time, validate};
use shoal_store::{self as store, Store, tree};

use crate::model::SpaceRef;

pub use migrations::SCHEMA;

pub mod alerts;
pub mod approvals;
mod code;
mod coordinators;
pub mod daemon;
pub mod edits;
pub mod follow_ups;
mod ids;
pub mod item_numbers;
mod migrations;
pub mod permissions;
pub mod queues;
pub mod scope;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod threads;

pub struct Coordination {
    store: Store,
    gates: Arc<Gates>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    signals: Arc<Signals>,
    operations: Arc<Operations>,
    /// The scope tokens approved commands take their permission's actions
    /// with.
    grants: permissions::Grants,
    told_left_out: edits::ToldLeftOut,
    records: Arc<dyn daemon::Records>,
}

impl Coordination {
    #[expect(
        clippy::too_many_arguments,
        reason = "what coordination shares with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        signals: Arc<Signals>,
        operations: Arc<Operations>,
        records: Arc<dyn daemon::Records>,
    ) -> Self {
        Self {
            store,
            gates,
            claims,
            config,
            notifications,
            signals,
            operations,
            grants: permissions::Grants::default(),
            told_left_out: edits::ToldLeftOut::default(),
            records,
        }
    }

    /// `id` and every space below it, `id` first.
    async fn subtree(&self, id: &SpaceId) -> Result<Vec<SpaceId>> {
        let id = id.to_owned();
        Ok(tree::subtree(&self.store.state(), &id))
    }

    /// Whether `id` is `ancestor` or a space below it.
    async fn within_subtree(&self, ancestor: &SpaceId, id: &SpaceId) -> Result<bool> {
        Ok(self.subtree(ancestor).await?.contains(id))
    }

    /// The spaces above `id`, nearest first.
    async fn ancestors(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        Ok(tree::ancestors(&self.store.state(), &id))
    }
}

#[cfg(test)]
mod stand_in;

#[cfg(test)]
mod specs;
