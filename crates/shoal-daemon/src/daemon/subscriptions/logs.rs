//! The logs requests read, a space's or Shoal's own, within the caller's
//! scope.
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::permitted_actions::Action;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    log::{LogEntry, LogFilter, LogTopic},
    space_names::SpaceSelector,
};

use crate::config::permissions::PermissionKey;
use crate::daemon::notifications::{About, AlertKind};
use crate::daemon::{
    Manager,
    events::{retention, shoal_log, space_log},
    scope::Caller,
};
use shoal_daemon_base::{alerts::NewAlert, events::Shown};

/// How far a removed space's log looks up for a space that still exists,
/// through the spaces removed above it.
const REMOVED_ANCESTORS: usize = 32;

impl Manager {
    /// The newest `limit` events of the log of the space `space` names, or
    /// of Shoal's without one, that `filter` shows, with the first turn
    /// after each agent start, oldest first.
    pub(crate) async fn log(
        &self,
        space: Option<&SpaceSelector>,
        filter: LogFilter,
        limit: u32,
    ) -> Result<Vec<LogEntry>> {
        let shown = match space {
            Some(space) => self.space_log(space, filter, limit).await?,
            None => shoal_log::read(&self.store, filter, limit).await?,
        };
        self.with_first_turns(shown, limit).await
    }

    /// The newest `limit` events of the log of the space `selector` names
    /// that `filter` shows, oldest first.
    pub(crate) async fn space_log(
        &self,
        selector: &SpaceSelector,
        filter: LogFilter,
        limit: u32,
    ) -> Result<Shown> {
        let id = self.log_space(selector).await?;
        space_log::read(&self.store, id, filter, limit).await
    }

    /// Point `selector` at the space whose log a scoped caller reads: one it
    /// reads, or a removed space that was below one. Shoal's log, without a
    /// space, is the user's.
    pub(in crate::daemon) async fn narrow_to_log(
        &self,
        caller: &Caller,
        selector: &mut Option<SpaceSelector>,
    ) -> Result<()> {
        let Some(selector) = selector else {
            let action = Action::new(PermissionKey::Notifications, "Shoal's log");
            return self
                .coordination
                .authorize_action(self, caller, action)
                .await;
        };
        let id = self.log_space(selector).await?;
        // A removed space's log is read through the nearest space above it
        // that remains, else space 0.
        let reached = self
            .nearest_existing(&id)
            .await?
            .unwrap_or_else(SpaceId::root);
        if !self
            .coordination
            .reaches(self, caller, &reached, Question::Read)
            .await?
        {
            let refusal = "workspace processes read only the logs of the spaces they read";
            let refused = (self.coordination).outside_scope(
                self,
                caller,
                &reached,
                refusal.to_owned(),
                Question::Read,
            );
            return Err(refused.await?);
        }
        *selector = SpaceSelector::id(&id);
        Ok(())
    }

    /// `topic` naming its space by ID, so a rename, or a later space taking
    /// its name, does not change the log a subscription follows.
    pub(in crate::daemon) async fn pin_log(&self, topic: LogTopic) -> Result<LogTopic> {
        let Some(space) = &topic.space else {
            return Ok(topic);
        };
        let id = self.log_space(space).await?;
        Ok(LogTopic {
            space: Some(SpaceSelector::id(&id)),
            ..topic
        })
    }

    /// The space `id` when it exists, else the nearest one that existed
    /// above it when it was removed, through the spaces removed above it;
    /// none once that walk leaves the tree.
    async fn nearest_existing(&self, id: &SpaceId) -> Result<Option<SpaceId>> {
        let mut space = id.clone();
        for _ in 0..REMOVED_ANCESTORS {
            if self.spaces.space_by_id(&space).await.is_ok() {
                return Ok(Some(space));
            }
            let removed = space.clone();
            match space_log::parent_at_removal(&self.store, removed).await? {
                Some(parent) => space = parent,
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The ID of the space `selector` names: one that exists, else a
    /// removed one whose events the journal keeps.
    pub(in crate::daemon) async fn log_space(&self, selector: &SpaceSelector) -> Result<SpaceId> {
        let error = match self.spaces.space_with_task(selector).await {
            Ok(space) => return Ok(space.id.clone()),
            Err(error) => error,
        };
        let removed = match selector.given_id().cloned() {
            Some(id) => space_log::removed(&self.store, id).await?,
            None => None,
        };
        removed.ok_or(error)
    }
}

impl Manager {
    /// Forget the events of each space gone for longer than its retention,
    /// and Shoal's own events older than the global retention, then drop
    /// each space's events past the journal's bound.
    pub(crate) async fn expire_events(&self) -> Result<()> {
        let expiry = retention::plan(self.store.state(), self, crate::time::UnixTime::now()).await;
        for space in expiry.spaces {
            while self
                .view
                .forget_removed(retention::forget_batch(&self.store, &space))
                .await?
            {}
        }
        retention::expire_shoal(&self.store, expiry.shoal_kept_from).await?;
        for reached in retention::bound(&self.store).await? {
            let space = reached.space.clone();
            self.alert_bound(reached).await?;
            retention::alerted(&self.store, space).await?;
        }
        Ok(())
    }

    /// Tell the user that the journal of a space reached its bound, which
    /// normal use never does.
    async fn alert_bound(&self, reached: shoal_store::journal::bound::Reached) -> Result<()> {
        let message = format!(
            "The log of this space holds more than {} {} events, which normal use never \
             reaches, so Shoal dropped the oldest",
            shoal_store::journal::bound::BOUND,
            reached.kind
        );
        // An alert that fails to record fails the sweep, which leaves the
        // space unalerted for the next one.
        let (about, message) = match self.spaces.find_space(&reached.space).await? {
            Some(space) => (About::space(&space.name, &space.id), message),
            None => {
                let message = format!("{message}: the removed space {}", reached.space);
                (About::named(None), message)
            }
        };
        let alert = NewAlert::shoal(AlertKind::JournalBounded, about, message);
        self.notifications.record_for_user(alert).await?;
        Ok(())
    }

    /// A consistent replay batch from a client's cursor, including an
    /// explicit expired or future one.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn space_events(
        &self,
        after: Option<crate::daemon::events::EventCursor>,
        limit: u32,
    ) -> Result<Vec<crate::daemon::events::EventItem>> {
        let (items, _) = crate::daemon::events::page(&self.store, after, None, limit).await?;
        Ok(items)
    }
}

mod turns;

#[cfg(test)]
mod tests;
