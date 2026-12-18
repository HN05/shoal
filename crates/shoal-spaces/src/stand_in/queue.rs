//! The agent queue, for the tests that queue no agent.
use std::collections::BTreeMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::blockers::Readiness;
use shoal_forge_types::items::reference::ItemInput;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::model::{KeptLaunch, QueueAdmission, QueueEntry, Space};
use shoal_protocol::progress::Blocker;
use shoal_protocol::protocol::operations::{LaunchRequest, QueuedLaunch};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::state::BlockerKind;

use crate::daemon::Queue;

/// An agent queue that holds nothing and holds back no start.
#[derive(Default)]
pub(crate) struct Empty;

impl Queue for Empty {
    fn agents_suspended(&self) -> bool {
        Default::default()
    }

    fn opening_readiness<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<Readiness>>> {
        Queue::opening_readiness(&Absent, id)
    }

    fn unstarted_launch<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptLaunch>>> {
        Box::pin(async { Ok(None) })
    }

    fn keep_carried_launch<'a>(
        &'a self,
        _: &'a SpaceId,
        _: KeptLaunch,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(anyhow::anyhow!("an empty queue keeps no launch")) })
    }

    fn kept_runs<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<shoal_protocol::handed_runs::KeptRun>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn keep_carried_runs<'a>(
        &'a self,
        _: &'a SpaceId,
        runs: Vec<shoal_protocol::handed_runs::KeptRun>,
    ) -> BoxFuture<'a, Result<()>> {
        let kept = runs.is_empty();
        Box::pin(async move {
            anyhow::ensure!(kept, "an empty queue keeps no runs");
            Ok(())
        })
    }

    fn tell_launch_failed<'a>(&'a self, _: &'a SpaceId, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn queue_start_agent<'a>(
        &'a self,
        place: (&'a Space, bool),
        launch: QueuedLaunch,
        follows: (
            Option<ItemInput>,
            shoal_daemon_base::blockers::WorkerBlockers,
        ),
    ) -> BoxFuture<'a, Result<QueueAdmission>> {
        Queue::queue_start_agent(&Absent, place, launch, follows)
    }

    fn queue_attach<'a>(
        &'a self,
        id: &'a QueueEntryId,
        space: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<()>> {
        Queue::queue_attach(&Absent, id, space)
    }

    fn disk_holds_back_starts(&self) -> BoxFuture<'_, Result<bool>> {
        Queue::disk_holds_back_starts(&Absent)
    }

    fn cancel_stopped_restores<'a>(
        &'a self,
        _: &'a SpaceId,
        _: &'a EndCause,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn end_handed_runs(&self, _: &SpaceId) {}

    fn space_blocker_target<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        named: &'a str,
    ) -> BoxFuture<'a, Result<shoal_daemon_base::blockers::Target>> {
        Queue::space_blocker_target(&Absent, repository, named)
    }

    fn check_blockers<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<()>> {
        Queue::check_blockers(&Absent, repository, blockers)
    }

    fn claimed_blockers<'a>(
        &'a self,
        _: Option<&'a RepositoryId>,
        _: (&'a SpaceId, u64),
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>> {
        Box::pin(async { Ok(blockers) })
    }

    fn cleared_locally<'a>(
        &'a self,
        _: Option<&'a RepositoryId>,
        _: BlockerKind,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn ensure_takes_worker<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn queue_agent<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        launch: LaunchRequest,
        blockers: shoal_daemon_base::blockers::WorkerBlockers,
        pr: Option<ItemInput>,
    ) -> BoxFuture<'a, Result<QueueEntry>> {
        Queue::queue_agent(&Absent, workspace, launch, blockers, pr)
    }

    fn start_stopped_restore<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        execution: &'a ExecutionId,
        env: BTreeMap<String, String>,
    ) -> BoxFuture<'a, Result<QueueEntry>> {
        Queue::start_stopped_restore(&Absent, workspace, execution, env)
    }
}
