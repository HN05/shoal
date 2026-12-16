//! What stops and replaces agents, for the tests whose agents saved
//! nothing.
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::stops::StopRequest;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::{LastSession, StoppedAgent};
use shoal_protocol::model::{HeldBy, QueueEntry, Space, StoppedSpace};
use shoal_protocol::protocol::QueuedLaunches;
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Agents;
use crate::scope::Caller;

/// Agents that left nothing to restore: no sessions, reports or
/// environments. `queued` says whether an agent of each space waits in the
/// agent queue.
pub(crate) struct Unsaved {
    pub(crate) queued: bool,
}

impl Agents for Unsaved {
    fn cleanup_orphan_sessions(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    fn agent_environments<'a>(
        &'a self,
        _: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<BTreeMap<String, String>>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn chat_environment<'a>(
        &'a self,
        chat: Space,
    ) -> BoxFuture<'a, Result<BTreeMap<String, OsString>>> {
        Agents::chat_environment(&Absent, chat)
    }

    fn fork_session<'a>(
        &'a self,
        space: &'a SpaceSelector,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<shoal_protocol::model::AgentSession>> {
        Agents::fork_session(&Absent, space, caller)
    }

    fn ensure_may_replace<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a mut SpaceSelector,
        replaces: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Agents::ensure_may_replace(&Absent, caller, selector, replaces)
    }

    fn ensure_replaceable<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>> {
        let queued = self.queued;
        Box::pin(async move {
            anyhow::ensure!(
                !queued,
                "space {} already has an agent in the agent queue",
                space.name
            );
            Ok(())
        })
    }

    fn hand_over_agent<'a>(
        &'a self,
        space: &'a Space,
        taking: crate::execution::recovery::LastSession,
    ) -> BoxFuture<'a, Result<()>> {
        Agents::hand_over_agent(&Absent, space, taking)
    }

    fn forget_last_sessions<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn forget_reports(&self, _: &SpaceId) {}

    fn forget_saved<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn save_restored<'a>(
        &'a self,
        _: &'a SpaceId,
        _: Vec<StoppedAgent>,
        _: Vec<LastSession>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn save_last_session<'a>(
        &'a self,
        _: &'a SpaceId,
        _: LastSession,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn idle_restores<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<HashSet<ExecutionId>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn restores_underway<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn asleep_hold<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<HeldBy>>> {
        Agents::asleep_hold(&Absent, id)
    }

    fn agent_queue_entry<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<QueueEntry>>> {
        Box::pin(async { Ok(None) })
    }

    fn note_interaction<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, ()> {
        Agents::note_interaction(&Absent, selector)
    }

    fn record_user_interaction<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, ()> {
        Agents::record_user_interaction(&Absent, caller, selector)
    }

    fn saved_executions<'a>(
        &'a self,
        _: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Vec<ExecutionId>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn stop_space<'a>(&'a self, _: &'a SpaceSelector, _: StopRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_space_manually<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        acknowledge_unproven: bool,
        launches: QueuedLaunches,
    ) -> BoxFuture<'a, Result<StoppedSpace>> {
        Agents::stop_space_manually(&Absent, selector, acknowledge_unproven, launches)
    }
}
