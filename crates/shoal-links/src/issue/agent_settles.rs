use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Key, State, Write,
    kinds::{OnRemove, Reference},
    space_records::SpaceKind,
};
use tokio::sync::Notify;

use crate::{Links, daemon::Daemon};

shoal_store::stored_record! {
    pub(crate) AgentSettleKind(StoredAgentSettle) kind agent_settle_requests {
        const REFERENCES: &'static [Reference<StoredAgentSettle>] = &[Reference::kind::<SpaceKind>(
            "space",
            |request| Some(Key::new(request.space.as_str())),
            OnRemove::Cascade,
        )];

        fn key(request: &StoredAgentSettle) -> Key {
            Key::new(request.space.as_str())
        }

        fn space(request: &StoredAgentSettle) -> Option<SpaceId> {
            Some(request.space.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = AgentSettleWriter;
    samples = vec![StoredAgentSettle {
        space: SpaceId::from("fix"),
    }];
}

/// A request whose cause no other record keeps, so that a daemon that stops
/// before serving it serves it at its next start.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAgentSettle {
    space: SpaceId,
}

#[derive(Default)]
pub struct AgentSettles {
    requested: Mutex<BTreeSet<SpaceId>>,
    wake: Notify,
}

impl AgentSettles {
    pub fn request(&self, id: &SpaceId) {
        self.lock().insert(id.clone());
        self.wake.notify_one();
    }

    fn take(&self) -> BTreeSet<SpaceId> {
        std::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeSet<SpaceId>> {
        self.requested
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

pub async fn run(links: Arc<Links>, daemon: Arc<dyn Daemon>) {
    // In-memory requests are lost with a stopped daemon, and the records
    // show which of them it left unserved.
    let unsettled = links.settle_unsettled_agents(&*daemon);
    links
        .slow_record
        .pass("unsettled agent assignees", unsettled)
        .await;
    loop {
        links
            .slow_record
            .pass("agent assignees", links.settle_requested_agents(&*daemon))
            .await;
        links.agent_settles.wake.notified().await;
    }
}

impl Links {
    pub fn agent_settles(&self) -> &AgentSettles {
        &self.agent_settles
    }

    pub async fn settle_requested_agents(&self, daemon: &dyn Daemon) {
        let stored = stored_requests(&self.store.state());
        let mut requested = self.agent_settles.take();
        requested.extend(stored.iter().cloned());
        for id in requested {
            self.settle_agent_assignees(daemon, &id).await;
            if stored.contains(&id) {
                self.forget_stored_request(&id).await;
            }
        }
    }

    async fn forget_stored_request(&self, id: &SpaceId) {
        let key = Key::new(id.as_str());
        let forgotten = self.store.write(move |tx| {
            tx.remove(&AgentSettleWriter::new(), &key);
            Ok(())
        });
        if let Err(error) = forgotten.await {
            shoal_daemon_base::log!("agent settle request of {id} not forgotten: {error:#}");
        }
    }
}

/// Stores a request in the transaction of its cause, which the caller follows
/// with an in-memory request to serve it now.
pub fn store_request(tx: &Write<'_>, id: &SpaceId) {
    let request = StoredAgentSettle { space: id.clone() };
    tx.put(&AgentSettleWriter::new(), request);
}

pub fn stored_requests(state: &State) -> BTreeSet<SpaceId> {
    (state.all::<AgentSettleKind>())
        .map(|request| request.space.clone())
        .collect()
}
