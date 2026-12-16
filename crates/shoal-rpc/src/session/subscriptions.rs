//! A connection's subscriptions, each a task that forwards a `shoal-client`
//! subscription's updates as notifications until the client unsubscribes
//! or the connection closes.
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use shoal_client::{connection::Daemon, subscriptions::Subscription};
use tokio::{sync::oneshot, task::JoinHandle};

use super::{Connection, Outgoing};
use crate::{
    failures::Failure,
    methods::subscriptions::{SubscriptionUpdate, UPDATE, Update},
};

#[derive(Default)]
pub(crate) struct Subscriptions {
    last: AtomicU64,
    /// The running subscriptions by ID. A task sends only while its entry
    /// stays, under this lock, so nothing follows an unsubscribe's reply.
    running: Mutex<HashMap<String, JoinHandle<()>>>,
}

impl Subscriptions {
    /// Forward `subscription`'s updates once `replied` resolves, under a
    /// new ID of the connection; the ID.
    pub(crate) fn start<D: Daemon + Send + Sync + 'static>(
        &self,
        subscription: Subscription<D>,
        replied: oneshot::Receiver<()>,
        connection: Arc<Connection>,
    ) -> String {
        let id = (self.last.fetch_add(1, Ordering::Relaxed) + 1).to_string();
        let mut running = self.running();
        let forwarding = forward(id.clone(), subscription, replied, connection);
        running.insert(id.clone(), tokio::spawn(forwarding));
        id
    }

    /// End the subscription `id`; whether it ran.
    pub(crate) fn stop(&self, id: &str) -> bool {
        let stopped = self.running().remove(id);
        stopped.inspect(JoinHandle::abort).is_some()
    }

    pub(crate) async fn close(&self) {
        let stopped: Vec<JoinHandle<()>> = self.running().drain().map(|(_, task)| task).collect();
        for task in stopped {
            task.abort();
            let _ = task.await;
        }
    }

    /// Send `message` for the subscription `id` while it runs; whether it
    /// still runs.
    fn send(&self, connection: &Connection, id: &str, message: Outgoing) -> bool {
        let running = self.running();
        let runs = running.contains_key(id);
        if runs {
            connection.send(message);
        }
        runs
    }

    fn forget(&self, id: &str) {
        self.running().remove(id);
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<String, JoinHandle<()>>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn forward<D: Daemon>(
    id: String,
    mut subscription: Subscription<D>,
    replied: oneshot::Receiver<()>,
    connection: Arc<Connection>,
) {
    let subscriptions = &connection.subscriptions;
    if replied.await.is_err() {
        return subscriptions.forget(&id);
    }
    loop {
        let (update, ended) = match subscription.next().await {
            Ok(update) => (Update::from(update), false),
            Err(error) => {
                let message = format!("{error:#}");
                let failure = Failure::of(&error);
                (Update::Ended { message, failure }, true)
            }
        };
        let params = SubscriptionUpdate {
            subscription: id.clone(),
            update,
        };
        let notification = connection.notification(UPDATE, &params);
        if !subscriptions.send(&connection, &id, notification) {
            return;
        }
        if ended {
            return subscriptions.forget(&id);
        }
    }
}
