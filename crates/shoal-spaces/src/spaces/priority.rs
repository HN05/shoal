//! The priority set on a space, which ranks its work in the agent queue
//! ahead of everything else.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::callers::reach::Question;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::super::scope::Caller;
use crate::model::QueueRequest;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::priority::Priority;

shoal_store::stored_record! {
    /// The priority set on a space, which goes with it.
    pub(crate) PriorityKind(StoredPriority) kind space_priority {
        const REFERENCES: &'static [Reference<StoredPriority>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |set| Some(Key::new(set.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(set: &StoredPriority) -> Key {
            Key::new(set.space_id.as_str())
        }

        fn space(set: &StoredPriority) -> Option<SpaceId> {
            Some(set.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PriorityWriter;
    samples = tests::priorities();
}

/// The priority set on a space.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPriority {
    space_id: SpaceId,
    priority: Priority,
}

/// The one set on it, else the default.
pub fn current(state: &State, id: &SpaceId) -> Priority {
    set_on(state, id).unwrap_or_default()
}

/// The one set on it, none where it has none of its own.
pub fn set_on(state: &State, id: &SpaceId) -> Option<Priority> {
    let set = state.get::<PriorityKind>(&Key::new(id.as_str()))?;
    Some(set.priority)
}

pub fn set(db: &Write<'_>, id: &SpaceId, priority: Priority) {
    let space_id = id.clone();
    db.put(
        &PriorityWriter::new(),
        StoredPriority { space_id, priority },
    );
}

impl Spaces {
    pub fn space_priority(&self, id: &SpaceId) -> Priority {
        current(&self.store.state(), id)
    }

    /// The priority set on the space, none where it has none of its own.
    pub fn priority_set_on(&self, id: &SpaceId) -> Option<Priority> {
        set_on(&self.store.state(), id)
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
        let ceiling = Ceiling::of(daemon, caller).await?;
        ceiling.given(&self.store.state(), priority)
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
        self.store
            .write(move |db| {
                set(db, &id, priority);
                Ok(())
            })
            .await
    }
}

pub(super) enum Ceiling {
    Unrestricted,
    Local(SpaceId),
    Remote(Priority),
}

impl Ceiling {
    pub(super) async fn of(daemon: &dyn Daemon, caller: &Caller) -> Result<Self> {
        let root = daemon
            .coordination()
            .reach_root(daemon.coordination_daemon(), caller, Question::Control)
            .await?;
        Ok(match (root, &caller.vouched) {
            (None, _) => Self::Unrestricted,
            (Some(_), Some(vouched)) => Self::Remote(vouched.priority),
            (Some(id), None) => Self::Local(id),
        })
    }

    pub(super) fn given(
        &self,
        state: &State,
        priority: Option<Priority>,
    ) -> Result<Option<Priority>> {
        let own = match self {
            Self::Unrestricted => return Ok(priority),
            Self::Local(id) => current(state, id),
            Self::Remote(priority) => *priority,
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
}

#[cfg(test)]
mod tests;
