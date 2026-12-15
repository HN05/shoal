use std::collections::HashMap;

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::State;

use super::{Readiness, waiting_entries};
use crate::{Agents, daemon::Records, state::QueueKind};

pub(in crate::queue) fn space_blocked(
    records: &dyn Records,
    state: &State,
    space: &SpaceId,
) -> bool {
    records
        .spaces()
        .progress(state, space)
        .is_some_and(|progress| !progress.blockers.is_empty())
}

impl Agents {
    pub(in crate::queue) fn launch_blocked(&self, state: &State, space: &SpaceId) -> bool {
        space_blocked(&*self.records, state, space)
    }

    pub(super) async fn hold_launches(
        &self,
        directory: &super::Directory<'_>,
        state: &State,
        readiness: &mut HashMap<QueueEntryId, Readiness>,
    ) {
        for entry in waiting_entries(state).filter(|entry| entry.kind() == QueueKind::Launch) {
            let Some(space) = &entry.space_id else {
                continue;
            };
            let Some(progress) = self.records.spaces().progress(state, space) else {
                continue;
            };
            for blocker in progress.blockers {
                let wait = readiness
                    .entry(entry.id.clone())
                    .or_insert(Readiness::Ready);
                let label =
                    if super::labels::removed(self.records.spaces(), state, directory, &blocker)
                        .await
                    {
                        shoal_protocol::progress::removed_blocker(
                            &shoal_store::spaces::shown(state, space),
                            &blocker.target,
                        )
                    } else {
                        blocker.target
                    };
                hold(wait, label);
            }
        }
    }
}

fn hold(readiness: &mut Readiness, target: String) {
    match readiness {
        Readiness::Ready => *readiness = Readiness::Waiting(vec![target]),
        Readiness::Waiting(items) if !items.contains(&target) => items.push(target),
        Readiness::Waiting(_) => {}
    }
}

#[cfg(test)]
mod tests;
