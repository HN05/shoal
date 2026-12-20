use std::collections::BTreeSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_store::watches::Interest;

use crate::daemon::{SpaceFacts, Summaries};

pub(super) struct NoFacts;

impl Summaries for NoFacts {
    fn summary_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>> {
        Box::pin(async { BTreeSet::new() })
    }

    fn space_facts<'a>(
        &'a self,
        _: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub(super) struct Unreadable(pub String);

impl Summaries for Unreadable {
    fn summary_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>> {
        Box::pin(async { BTreeSet::new() })
    }

    fn space_facts<'a>(
        &'a self,
        _: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>> {
        Box::pin(async { Err(anyhow::anyhow!("{}", self.0)) })
    }
}
