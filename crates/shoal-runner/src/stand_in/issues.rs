//! The issues spaces are assigned and wait for, as a test records them.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::{Assignments, Blockers};

impl Assignments for Recorded {
    fn assigned_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>> {
        let issues = self.assigned.lock().unwrap().clone();
        Box::pin(async move { Ok(issues) })
    }
}

impl Blockers for Recorded {
    fn blocking_issues(&self) -> BoxFuture<'_, Result<HashMap<ItemRef, Vec<SpaceId>>>> {
        let issues = self.blocking.lock().unwrap().clone();
        Box::pin(async move { Ok(issues) })
    }
}
