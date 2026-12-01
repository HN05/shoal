//! A terminal host that records each demo it is asked to place, and whose
//! places show what a test gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::demos::Launch;

use super::Recorded;
use crate::daemon::{Hosts, Placement};

impl Hosts for Recorded {
    fn place_demo(&self, placement: Placement) -> Result<()> {
        if *self.0.placing_fails.lock().unwrap() {
            *self.0.failed_placings.lock().unwrap() += 1;
            anyhow::bail!("the worker did not start");
        }
        self.0.placements.lock().unwrap().push(placement);
        self.0.acted.notify_waiters();
        Ok(())
    }

    fn demo_screen<'a>(&'a self, _: &'a Launch) -> BoxFuture<'a, Result<String>> {
        let screen = self.0.screen.lock().unwrap().clone();
        Box::pin(async { Ok(screen) })
    }
}
