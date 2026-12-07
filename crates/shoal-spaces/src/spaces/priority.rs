//! The priority set on a space, which ranks its work in the agent queue
//! ahead of everything else.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_store::Write;

use super::super::scope::Caller;
use crate::model::QueueRequest;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{priority::Prioritized, space_names::SpaceSelector};
use shoal_schedule::priority::Priority;

/// The one set on it, else the default.
pub fn current(db: &Connection, id: &SpaceId) -> Result<Priority> {
    Ok(set_on(db, id)?.unwrap_or_default())
}

/// The one set on it, none where it has none of its own.
pub fn set_on(db: &Connection, id: &SpaceId) -> Result<Option<Priority>> {
    Ok(db
        .query_row(
            "SELECT priority FROM space_priority WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set(db: &Write<'_>, id: &SpaceId, priority: Priority) -> Result<()> {
    db.execute(
        "INSERT INTO space_priority(space_id,priority) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET priority=excluded.priority",
        params![id, priority],
    )?;
    Ok(())
}

impl Spaces {
    /// The caller's scope reaches the space.
    pub async fn set_priority(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        priority: Priority,
    ) -> Result<Prioritized> {
        let space = self.space(selector).await?;
        self.given_priority(daemon, caller, Some(priority)).await?;
        self.change_priority(&space.id, priority).await?;
        Ok(Prioritized {
            space: space.name.to_owned(),
            priority,
        })
    }

    pub async fn space_priority(&self, id: &SpaceId) -> Result<Priority> {
        let id = id.clone();
        self.store.read(move |tx| current(tx, &id)).await
    }

    /// The priority set on the space, none where it has none of its own.
    pub async fn priority_set_on(&self, id: &SpaceId) -> Result<Option<Priority>> {
        let id = id.clone();
        self.store.read(move |tx| set_on(tx, &id)).await
    }

    /// What `priority` asks, or with none the default. A caller whose scope
    /// has a root of its own gives at most its own space's, as it gives only
    /// permissions it holds: asking for more is refused, and asking for none
    /// gives its own when that is lower. One whose scope reaches every space
    /// gives any.
    pub async fn given_priority(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        priority: Option<Priority>,
    ) -> Result<Option<Priority>> {
        let Some(root) = daemon
            .coordination()
            .reach_root(daemon.coordination_daemon(), caller)
            .await?
        else {
            return Ok(priority);
        };
        // Another machine vouches for its own space's, the root.
        let own = match &caller.vouched {
            Some(vouched) => vouched.priority,
            None => self.space_priority(&root).await?,
        };
        match priority {
            Some(priority) => {
                ensure!(
                    priority <= own,
                    "scoped processes give a priority of at most their own space's, {own}"
                );
                Ok(Some(priority))
            }
            None => Ok((own < Priority::default()).then_some(own)),
        }
    }

    /// Until the workspace's issue is read: the highest priority the labels
    /// of that issue map to under `[priority.labels]` of `repository`.
    pub async fn launch_priority(
        &self,
        daemon: &dyn Daemon,
        request: &QueueRequest,
        repository: &RepositoryId,
    ) -> Result<Option<Priority>> {
        let labels = (request.start.launch.issue.as_ref()).map_or(&[][..], |issue| &issue.labels);
        if labels.is_empty() {
            return Ok(None);
        }
        let settings = daemon.settings().repository_settings(repository).await?;
        let labels = labels.iter().map(String::as_str);
        Ok(settings.priority.of_labels(labels))
    }

    /// The priority a new space starts at, as its recording gives it.
    pub async fn give_priority(&self, id: &SpaceId, priority: Option<Priority>) -> Result<()> {
        let Some(priority) = priority else {
            return Ok(());
        };
        let id = id.clone();
        self.store.write(move |db| set(db, &id, priority)).await
    }

    /// Change the priority set on the space `id`, unless the claim of its
    /// pooled start may remove it, which the record it sends no longer
    /// reads.
    pub(crate) async fn change_priority(&self, id: &SpaceId, priority: Priority) -> Result<()> {
        let (id, records) = (id.clone(), self.records.clone());
        (self.store)
            .write(move |db| {
                super::pooled::ensure_staying(&db.read(), &*records, &id)?;
                set(db, &id, priority)
            })
            .await
    }
}

#[cfg(test)]
mod tests;
