use std::collections::HashSet;

use anyhow::Result;
use shoal_coordination::{approvals::row::pending, threads::turns};
use shoal_hub::daemon::WaitingRecords;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{approvals::ApprovalRequest, threads::Thread};
use shoal_store::{Key, Read, State, watches::Interest};

use super::HubRecords;

impl WaitingRecords for HubRecords {
    fn interests(&self) -> Vec<Interest> {
        turns::interests()
            .into_iter()
            .chain([pending::interest()])
            .collect()
    }

    fn decided_by(&self, state: &State, space: &SpaceId) -> Vec<Key> {
        pending::decided_by(state, space)
    }

    fn threads_involving(&self, state: &State, space: &SpaceId) -> Vec<i64> {
        turns::involving(state, space)
    }

    fn pending_requests(
        &self,
        read: &Read<'_>,
        keys: Option<&HashSet<Key>>,
    ) -> Result<Vec<ApprovalRequest>> {
        pending::requests(read, keys)
    }

    fn waiting_threads(&self, read: &Read<'_>, ids: Option<&HashSet<i64>>) -> Result<Vec<Thread>> {
        turns::waiting(read, ids)
    }
}
