use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_hub::daemon::{GrantedAssignees, LeftPool, LinkRecords, Links, PooledAssignees};
use shoal_ids::space_ids::SpaceId;
use shoal_links::issue::{assignees::Dropped, pooled};
use shoal_protocol::{
    hub::pool::{CarriedLogin, PooledTask},
    space_names::SpaceName,
};
use shoal_store::Write;

use super::HubRecords;
use crate::daemon::Manager;

impl Links for Manager {
    fn awaiting_activity(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        let awaiting = shoal_links::wait::followed::awaiting_activity(&self.store.state());
        Box::pin(std::future::ready(awaiting))
    }
}

impl PooledAssignees for Manager {
    fn settle_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.links.settle_pooled_assignees(self, space, name))
    }

    fn release_pooled_assignees(&self, left: LeftPool) -> BoxFuture<'_, ()> {
        let LeftPool {
            space,
            name,
            logins,
            issues,
            origin,
        } = left;
        let left = pooled::Left {
            dropped: (logins.into_iter())
                .map(|(url, login)| Dropped { url, login })
                .collect(),
            issues,
            origin,
        };
        Box::pin(async move {
            (self.links)
                .release_pooled_assignees(self, &space, &name, left)
                .await
        })
    }
}

impl GrantedAssignees for Manager {
    fn take_on_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        carried: Vec<CarriedLogin>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.take_on_pooled_assignees(space, carried))
    }
}

impl LinkRecords for HubRecords {
    fn pool_issues(&self, tx: &Write<'_>, task: &PooledTask) -> Result<()> {
        pooled::pool(
            tx,
            &task.space,
            &task.issues,
            task.request.origin.as_deref(),
        );
        Ok(())
    }

    fn grant_issues(&self, tx: &Write<'_>, space: &SpaceId) -> Result<Vec<CarriedLogin>> {
        Ok(pooled::grant(tx, space))
    }

    fn hand_over_issues(&self, tx: &Write<'_>, space: &SpaceId) -> Result<()> {
        pooled::hand_over(tx, space);
        Ok(())
    }

    fn release_issues(&self, tx: &Write<'_>, task: &PooledTask) -> Result<Option<LeftPool>> {
        let left = pooled::leave(tx, &task.space);
        if left.issues.is_empty() {
            return Ok(None);
        }
        Ok(Some(LeftPool {
            space: task.space.clone(),
            name: task.name.clone(),
            logins: (left.dropped.into_iter())
                .map(|dropped| (dropped.url, dropped.login))
                .collect(),
            issues: left.issues,
            origin: left.origin,
        }))
    }
}
