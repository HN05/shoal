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

pub(crate) struct Subscriptions {
    last: AtomicU64,
    /// The running subscriptions by ID, none once the connection closed. A
    /// task sends only while its entry stays, under this lock, so nothing
    /// follows an unsubscribe's reply or the close.
    running: Mutex<Option<HashMap<String, JoinHandle<()>>>>,
}

impl Default for Subscriptions {
    fn default() -> Self {
        Self {
            last: AtomicU64::default(),
            running: Mutex::new(Some(HashMap::new())),
        }
    }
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
        self.register(|id| tokio::spawn(forward(id, subscription, replied, connection)))
    }

    /// Run the task `spawn` starts under a new ID, unless the connection
    /// closed, as a subscribe call that completes despite its cancellation
    /// finds it; the ID.
    fn register(&self, spawn: impl FnOnce(String) -> JoinHandle<()>) -> String {
        let id = (self.last.fetch_add(1, Ordering::Relaxed) + 1).to_string();
        if let Some(running) = self.running().as_mut() {
            running.insert(id.clone(), spawn(id.clone()));
        }
        id
    }

    /// End the subscription `id`; whether it ran.
    pub(crate) fn stop(&self, id: &str) -> bool {
        let stopped = self
            .running()
            .as_mut()
            .and_then(|running| running.remove(id));
        stopped.inspect(JoinHandle::abort).is_some()
    }

    /// End every subscription, and refuse any that starts later.
    pub(crate) async fn close(&self) {
        let stopped = self.running().take().unwrap_or_default();
        for task in stopped.into_values() {
            task.abort();
            let _ = task.await;
        }
    }

    /// Send `message` for the subscription `id` while it runs; whether it
    /// still runs.
    fn send(&self, connection: &Connection, id: &str, message: Outgoing) -> bool {
        let running = self.running();
        let runs = (running.as_ref()).is_some_and(|running| running.contains_key(id));
        if runs {
            connection.send(message);
        }
        runs
    }

    fn forget(&self, id: &str) {
        if let Some(running) = self.running().as_mut() {
            running.remove(id);
        }
    }

    fn running(&self) -> std::sync::MutexGuard<'_, Option<HashMap<String, JoinHandle<()>>>> {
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

#[cfg(test)]
mod tests;
