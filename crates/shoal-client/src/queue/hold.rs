use std::time::Duration;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::protocol::QueueMethod;
use tokio::{io::AsyncReadExt as _, sync::oneshot};

use crate::connection::{Daemon, open, stream_closed};

const HOLD_RETRY: Duration = Duration::from_secs(1);

/// Keeps a starting entry's slot, or a waiting entry out of admission for
/// its holder to start, while it lives, until the entry leaves the queue.
/// It reconnects after a daemon restart.
pub struct Hold(tokio::task::JoinHandle<()>);

impl Hold {
    /// Returns once the daemon holds the slot, ends the entry or cannot be
    /// reached. A daemon at its connection limit closes the hold unanswered,
    /// so preparation waits instead of outliving the reservation.
    pub async fn start(
        daemon: &(impl Daemon + Clone + Send + 'static),
        entry: &QueueEntryId,
    ) -> Self {
        let (settled, held) = oneshot::channel();
        let hold = Self(tokio::spawn(keep(daemon.clone(), entry.clone(), settled)));
        let _ = held.await;
        hold
    }
}

async fn keep(daemon: impl Daemon, entry: QueueEntryId, settled: oneshot::Sender<()>) {
    let mut settled = Some(settled);
    loop {
        let method = QueueMethod::QueueHold {
            entry: entry.clone(),
        };
        let opened = open(&daemon, method).await;
        if !matches!(&opened, Err(error) if stream_closed(error))
            && let Some(settled) = settled.take()
        {
            let _ = settled.send(());
        }
        if let Ok((mut stream, body)) = opened {
            // A refusal means the agent took the slot over or the entry ended.
            if body.into_result().is_err() {
                return;
            }
            let mut closed = [0u8; 1];
            let _ = stream.read(&mut closed).await;
        }
        crate::clock::sleep(HOLD_RETRY).await;
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.abort();
    }
}
