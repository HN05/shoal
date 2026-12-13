use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use futures_util::{StreamExt, stream};
use shoal_forge::{transport::limits::rate_limited, updates::Snapshot};
use shoal_forge_types::items::reference::ItemRef;
use tokio::sync::OnceCell;

use super::history::{History, Previous};
use crate::{
    Links,
    wait::{
        reads::{ITEMS_READ_AT_ONCE, Lookup},
        starts::PollStart,
        turns::Turn,
    },
};

type Read = Arc<OnceCell<Result<Snapshot>>>;

pub(in crate::wait) struct Pass {
    pub start: PollStart,
    previous: Previous,
    turns: Mutex<HashMap<ItemRef, Turn>>,
    reads: Mutex<HashMap<ItemRef, Read>>,
}

impl Pass {
    pub fn new(start: PollStart, previous: Previous) -> Self {
        Self {
            start,
            previous,
            turns: Mutex::default(),
            reads: Mutex::default(),
        }
    }

    pub fn save(self, history: &History) {
        let reads = self.reads.into_inner().unwrap_or_else(|e| e.into_inner());
        let successful = reads.into_iter().filter_map(|(item, read)| {
            let snapshot = Arc::into_inner(read)?.into_inner()?.ok()?;
            Some((item, snapshot))
        });
        history.save(self.previous.advance(self.start.at, successful));
    }

    // Sharing our read can change whose turn the next space would see.
    pub fn turn(&self, item: &ItemRef, decide: impl FnOnce() -> Turn) -> Turn {
        self.turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(item.clone())
            .or_insert_with(decide)
            .clone()
    }

    fn read(&self, item: &ItemRef) -> Read {
        self.reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(item.clone())
            .or_default()
            .clone()
    }

    pub async fn activity(
        &self,
        links: &Links,
        items: Vec<Lookup>,
    ) -> (Vec<(String, Snapshot)>, Result<()>) {
        let mut results = stream::iter(items)
            .map(|lookup| async move {
                let read = self.read(&lookup.item);
                let result = read
                    .get_or_init(|| links.polled_item_activity(&lookup, &self.previous))
                    .await;
                let snapshot = result.as_ref().map_err(copy_failure)?;
                Ok((lookup.item.to_string(), snapshot.clone()))
            })
            .buffered(ITEMS_READ_AT_ONCE);
        let mut observations = Vec::new();
        let mut outcome = Ok(());
        while let Some(result) = results.next().await {
            match result {
                Ok(read) => observations.push(read),
                Err(error) => outcome = outcome.and(Err(error)),
            }
        }
        (observations, outcome)
    }
}

fn copy_failure(error: &anyhow::Error) -> anyhow::Error {
    match rate_limited(error) {
        Some(limit) => limit.clone().into(),
        None => anyhow::anyhow!("{error:#}"),
    }
}
