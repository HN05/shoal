//! The spaces' records in the service's store.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::Interest;
use shoal_store::{Key, Read, State, Write};

use super::Recorded;
use crate::daemon::{SpaceRecords, SpaceStatus};

impl SpaceRecords for Recorded {
    /// A test's spaces change in memory.
    fn admission_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn opened_chat(&self, _: &Write<'_>, _: &str, _: &SpaceId) {}
    fn progress(&self, _state: &State, id: &SpaceId) -> Option<shoal_protocol::progress::Progress> {
        self.spaces
            .lock()
            .unwrap()
            .iter()
            .find(|space| space.id == *id)?
            .progress
            .clone()
    }

    fn selected_space(&self, state: &State, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
        let Some(id) = selector.given_id() else {
            return Ok(None);
        };
        let exists = shoal_store::spaces::exists(state, id);
        Ok(exists.then(|| id.to_owned()))
    }

    fn parent_ids(&self, state: &State) -> HashMap<SpaceId, SpaceId> {
        (shoal_store::parent_records::links(state))
            .map(|link| (link.space_id.clone(), link.parent_id.clone()))
            .collect()
    }

    fn alert_refusal(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_daemon_base::alerts::Refused> {
        let present = shoal_store::spaces::exists(state, id);
        (!present).then(|| shoal_daemon_base::alerts::Refused::Absent(id.clone()))
    }

    /// A space is done once its record holds a completion.
    fn removal_settled(&self, _: &State, _: &SpaceId) -> bool {
        true
    }

    fn space_done(&self, _: &State, id: &SpaceId) -> bool {
        let spaces = self.spaces.lock().unwrap();
        spaces
            .iter()
            .any(|space| space.id == *id && space.completion.is_some())
    }

    /// The test's spaces are done in memory, which announces nothing.
    fn done_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn record_space_mode(
        &self,
        _: &Write<'_>,
        _: &SpaceId,
        _: &ModeName,
        _: &PermissionsConfig,
    ) -> Result<()> {
        Ok(())
    }

    /// No agent hands over.
    fn conversion_restarts(
        &self,
        _: &State,
        _: &SpaceId,
        _: OperationId,
        _: &ExecutionId,
    ) -> Result<bool> {
        Ok(false)
    }

    fn switching_agent(&self, _: &State, _: &SpaceId) -> bool {
        false
    }

    /// No chat converts into a workspace.
    fn converting_to_workspaces(&self, _: &State) -> HashSet<SpaceId> {
        HashSet::new()
    }

    fn conversion_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn moving_spaces(&self, _: &State) -> HashSet<SpaceId> {
        self.moving.lock().unwrap().clone()
    }

    /// A test's workspace writes the worktree it works in, unless the test
    /// gave it read access there.
    fn writing_their_worktrees(&self, _: &State) -> HashSet<SpaceId> {
        let spaces = self.spaces.lock().unwrap();
        (spaces.iter())
            .filter(|space| {
                space.worktree().is_some_and(|own| {
                    !(space.accesses.iter()).any(|access| {
                        access.worktree.id == own.id
                            && access.access == shoal_protocol::model::Access::Read
                    })
                })
            })
            .map(|space| space.id.clone())
            .collect()
    }

    fn status_interests(&self, id: &SpaceId) -> Vec<Interest> {
        vec![Interest::one::<SpaceKind>(Key::new(id.as_str()))]
    }

    fn space_status(
        &self,
        read: &Read<'_>,
        id: &SpaceId,
        pushing: &dyn Fn(&str) -> bool,
    ) -> Result<Option<SpaceStatus>> {
        Absent.space_status(read, id, pushing)
    }
}
