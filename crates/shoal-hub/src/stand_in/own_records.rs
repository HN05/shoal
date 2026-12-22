use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        changes::{Changes, Member},
        cursors::LogId,
    },
};
use tokio::sync::broadcast;

use crate::daemon::{OwnRecords, OwnSnapshot};

/// A view whose snapshot a test sets and whose batches it sends, on a
/// channel that keeps two, so a third unread batch makes the copy lag.
#[derive(Clone)]
pub(crate) struct OwnView {
    pub log: LogId,
    pub snapshot: Arc<Mutex<(Sequence, Vec<Member>)>>,
    pub changes: broadcast::Sender<Arc<Changes>>,
}

impl OwnView {
    pub(crate) fn new(sequence: Sequence, members: Vec<Member>) -> Self {
        Self {
            log: LogId::generate(),
            snapshot: Arc::new(Mutex::new((sequence, members))),
            changes: broadcast::channel(2).0,
        }
    }
}

impl OwnRecords for OwnView {
    fn changes(&self) -> broadcast::Receiver<Arc<Changes>> {
        self.changes.subscribe()
    }

    fn snapshot(&self) -> BoxFuture<'_, Result<OwnSnapshot>> {
        let (sequence, members) = self.snapshot.lock().unwrap().clone();
        let log = self.log.clone();
        Box::pin(async move {
            Ok(OwnSnapshot {
                log,
                sequence,
                members,
            })
        })
    }
}
