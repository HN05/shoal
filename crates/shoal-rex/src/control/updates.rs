use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use tokio::sync::{Notify, mpsc};

use super::Update;

// The server closes a connection that falls 8 MiB behind. This bounds the client's own queue.
pub(super) const MAX_QUEUED_UPDATES: usize = 16_384;

/// The snapshots and events of a control connection, in order.
pub struct Updates {
    receiver: mpsc::UnboundedReceiver<Update>,
    backlog: Arc<Backlog>,
}

impl Updates {
    pub async fn next(&mut self) -> Option<Update> {
        let update = self.receiver.recv().await?;
        if self.backlog.queued.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.backlog.drained.notify_one();
        }
        Some(update)
    }
}

/// Sends updates to the caller and tracks how many the caller has yet to read.
pub(super) struct Outbox {
    updates: mpsc::UnboundedSender<Update>,
    backlog: Arc<Backlog>,
}

#[derive(Default)]
struct Backlog {
    queued: AtomicUsize,
    drained: Notify,
}

pub(super) fn channel() -> (Outbox, Updates) {
    let (updates, receiver) = mpsc::unbounded_channel();
    let backlog = Arc::new(Backlog::default());
    let outbox = Outbox {
        updates,
        backlog: backlog.clone(),
    };
    (outbox, Updates { receiver, backlog })
}

impl Outbox {
    /// Queues an update and returns whether the caller is within [`MAX_QUEUED_UPDATES`].
    #[must_use]
    pub(super) fn send(&self, update: Update) -> bool {
        // Count first, so the reader never takes an update before it is counted.
        let queued = self.backlog.queued.fetch_add(1, Ordering::AcqRel) + 1;
        if self.updates.send(update).is_err() {
            self.backlog.queued.fetch_sub(1, Ordering::AcqRel);
            return true;
        }
        queued <= MAX_QUEUED_UPDATES
    }

    /// Waits until the caller has read every queued update or stopped reading for good.
    pub(super) async fn drained(&self) {
        loop {
            let drained = self.backlog.drained.notified();
            if self.backlog.queued.load(Ordering::Acquire) == 0 {
                return;
            }
            tokio::select! {
                () = drained => {}
                () = self.updates.closed() => return,
            }
        }
    }
}
