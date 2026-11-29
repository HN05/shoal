//! The hub, which records what each hand-over took and why, and answers
//! with where a test says the spaces went.
use std::collections::HashSet;
use std::sync::atomic::Ordering;

use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::{Handed, Handing, Leaving};
use shoal_protocol::model::Space;

use super::Recorded;
use crate::daemon::Handovers;

impl Handovers for Recorded {
    fn hands_over(&self, _: Leaving) -> BoxFuture<'_, bool> {
        let hands_over = self.hands_over.load(Ordering::SeqCst);
        Box::pin(async move { hands_over })
    }

    fn hand_over(
        &self,
        _: tokio::time::Instant,
        handing: Handing,
        leaving: Leaving,
    ) -> BoxFuture<'_, Vec<(Space, Handed)>> {
        self.handings.lock().unwrap().push(handing);
        self.leavings.lock().unwrap().push(leaving);
        let handed = std::mem::take(&mut *self.handed.lock().unwrap());
        self.handing_started.notify_one();
        Box::pin(async move {
            let _gate = self.handing_gate.read().await;
            handed
        })
    }

    fn announce_shutdown(
        &self,
        _: tokio::time::Instant,
        gone: HashSet<SpaceId>,
        busy: HashSet<SpaceId>,
    ) -> BoxFuture<'_, ()> {
        self.shutdowns.lock().unwrap().push((gone, busy));
        self.handing_started.notify_one();
        Box::pin(async move {
            let _gate = self.handing_gate.read().await;
        })
    }

    fn stay(&self) -> BoxFuture<'_, ()> {
        self.stays.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }
}
