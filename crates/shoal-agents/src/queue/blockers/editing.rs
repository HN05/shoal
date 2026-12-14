use anyhow::Result;
use shoal_daemon_base::blockers::{LaunchWaits, Target};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{State, Write};

use super::{carried_target, elsewhere::Directory, records, space};
use crate::{
    Agents,
    daemon::Daemon,
    queue::{
        failures,
        store::{
            self,
            record::{self, Entry, StoredQueued},
        },
    },
    state::{BlockerKind, QueueKind, QueueState},
};

impl Agents {
    pub async fn space_blocker_target(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        named: &str,
    ) -> Result<Target> {
        let refused = match space(&self.store.state(), &*self.records, None, repository, named) {
            Ok(target) => return Ok(target),
            Err(error) => error,
        };
        if let Ok(selector) = SpaceSelector::parse(named)
            && let Some(id) = Directory::new(daemon).find(&selector).await?.id()
        {
            return Ok((BlockerKind::Space, id.to_string()));
        }
        Err(refused)
    }
}

fn pending<'s>(state: &'s State, space: &SpaceId) -> Option<Entry<'s>> {
    record::of_space(state, space)
        .into_iter()
        .find(|entry| entry.kind() == QueueKind::Launch && entry.state() == QueueState::Queued)
}

pub fn launch_waits(state: &State, space: &SpaceId) -> LaunchWaits {
    if let Some(entry) = pending(state, space) {
        return LaunchWaits {
            targets: store::waited_for(state, entry.id())
                .into_iter()
                .map(|wait| (wait.kind, wait.target))
                .collect(),
            assignments: entry.queued.launch().unwrap().assignment_blockers.clone(),
        };
    }
    let Some(failed) = failures::stored::of_space(state, space) else {
        return LaunchWaits::default();
    };
    LaunchWaits {
        targets: failed.failure.blockers.iter().map(carried_target).collect(),
        assignments: failed.failure.assignment_blockers.clone(),
    }
}

pub fn retain_waits(tx: &Write<'_>, space: &SpaceId, waits: LaunchWaits) -> Result<()> {
    let state = tx.state();
    if let Some(entry) = pending(&state, space) {
        for row in records::of_entry(&state, entry.id()) {
            if row.kind != BlockerKind::Setup
                && !waits.targets.contains(&(row.kind, row.target.clone()))
            {
                records::remove(tx, row);
            }
        }
        record::update_queued(tx, entry.id(), |queued| {
            if let StoredQueued::Launch(launch) = queued {
                launch.assignment_blockers = waits.assignments;
            }
        })?;
    } else if let Some(mut failed) = failures::stored::of_space(&state, space).cloned() {
        failed
            .failure
            .blockers
            .retain(|item| waits.targets.contains(&carried_target(item)));
        failed.failure.assignment_blockers = waits.assignments;
        failures::stored::put(tx, failed);
    }
    Ok(())
}
