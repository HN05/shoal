//! The spaces of other machines and of the hub's pool that a queued launch
//! here waits for, as the hub's directory lists them.
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::Listed;
use shoal_protocol::space_names::SpaceSelector;
use tokio::sync::OnceCell;

use super::Progress;
use crate::daemon::Daemon;

/// The spaces of other machines that blockers name, by the selector each
/// blocker gives, with the ID the hub's directory lists for it.
#[derive(Debug, Clone, Default)]
pub struct SpacesElsewhere(HashMap<String, SpaceId>);

impl SpacesElsewhere {
    pub(super) fn insert(&mut self, selector: String, id: SpaceId) {
        self.0.insert(selector, id);
    }

    /// The space of another machine that `selector` names.
    pub(super) fn get(&self, selector: &str) -> Option<&SpaceId> {
        self.0.get(selector)
    }
}

/// The hub's directory, read at most once, and only once a blocker names a
/// space this machine does not hold.
pub(super) struct Directory<'a> {
    daemon: &'a dyn Daemon,
    read: OnceCell<Option<Vec<Listed>>>,
}

impl<'a> Directory<'a> {
    pub(super) fn new(daemon: &'a dyn Daemon) -> Self {
        Self {
            daemon,
            read: OnceCell::new(),
        }
    }

    /// The space `selector` names, as the directory lists it on another
    /// machine or in the hub's pool; none where it lists none, or the
    /// machine is in no hub.
    pub(super) async fn listed(&self, selector: &SpaceSelector) -> Result<Option<&Listed>> {
        let read = (self.read)
            .get_or_try_init(|| self.daemon.elsewhere().spaces_elsewhere())
            .await?;
        Ok((read.iter().flatten())
            .find(|listed| selector.selects(&listed.space.id, listed.space.number)))
    }
}

/// How a blocker on the space `id` of another machine stands, as the
/// directory lists it, `found`: done once its machine records it done, and
/// waiting while it works or waits in the hub's pool, whose start has done
/// nothing yet. A space the directory lists nowhere was removed, which
/// leaves nothing to wait for. One the hub cannot be asked about waits.
pub(super) fn progress(id: &SpaceId, found: Result<Option<&Listed>>) -> Progress {
    let listed = match found {
        Err(_) => return Progress::Waiting(id.to_string()),
        Ok(None) => return Progress::Complete,
        Ok(Some(listed)) => &listed.space,
    };
    let name = listed.name.to_string();
    let done = (listed.space_state.as_ref()).is_some_and(|state| state.work.done.is_some());
    match done && !listed.pooled {
        true => Progress::Done(name),
        false => Progress::Waiting(name),
    }
}

#[cfg(test)]
pub(crate) mod tests;
