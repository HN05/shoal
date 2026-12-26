//! The agents the spaces start, stop and restore, through the agents' service.
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge_types::items::reference::ItemInput;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{LastSession, ProxyRetry, StoppedAgent};
use shoal_protocol::model::{
    Execution, QueueAdmission, QueueEntry, RunningAgent, Space, StoppedSpace,
};
use shoal_protocol::processes::Identity;
use shoal_protocol::progress::Blocker;
use shoal_protocol::protocol::QueuedLaunches;
use shoal_protocol::protocol::operations::{LaunchRequest, QueuedLaunch};
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::state::BlockerKind;
use shoal_spaces::daemon::{CallerAgent, Restarting};

use crate::daemon::{
    Manager,
    alerts::AlertKind,
    scope::{Caller, Need, Reading, confine_target},
};
use shoal_daemon_base::blockers::Readiness;
use shoal_daemon_base::callers::Requester;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_daemon_base::stops::{StopPolicy, StopRequest};

impl shoal_spaces::daemon::Agents for Manager {
    fn cleanup_orphan_sessions(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.agents.cleanup_orphan_sessions(self))
    }

    fn agent_environments<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<BTreeMap<String, String>>>> {
        Box::pin(self.agents.agent_environments(id))
    }

    fn fork_session<'a>(
        &'a self,
        space: &'a SpaceSelector,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<shoal_protocol::model::AgentSession>> {
        Box::pin(async move {
            // As an `AgentSession` request is: a scoped caller forks only a
            // space its scope reaches.
            let mut space = space.clone();
            if !caller.controls_every_space() {
                confine_target(
                    self,
                    caller,
                    &mut space,
                    Need::ReadControlled(Reading::Only),
                )
                .await?;
            }
            (self.agents)
                .agent_session(self, &space, caller.execution_id())
                .await
        })
    }

    fn chat_environment<'a>(
        &'a self,
        chat: Space,
    ) -> BoxFuture<'a, Result<BTreeMap<String, OsString>>> {
        Box::pin(async move {
            let home = self.agents.chat_execution_home(self, chat).await?;
            let (_, values, _) = self.agents.joining_environment(home).await?;
            Ok(values)
        })
    }

    fn ensure_may_replace<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a mut SpaceSelector,
        replaces: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.agents
                .ensure_may_replace(self, caller, selector, replaces),
        )
    }

    fn ensure_replaceable<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.ensure_replaceable(space))
    }

    fn hand_over_agent<'a>(
        &'a self,
        space: &'a Space,
        taking: LastSession,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.agents
                .discard_replaced_worker(self, space, Some(taking)),
        )
    }

    fn follow_up_records(&self, follow_ups: ForeignFollowUps) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            match follow_ups.into_inner::<shoal_agents::follow_ups::FollowUps>() {
                Ok(follow_ups) => self.agents.follow_up(self, follow_ups).await,
                Err(other) => shoal_daemon_base::log!("the agents cannot follow up {other:?}"),
            }
        })
    }

    fn forget_reports(&self, id: &SpaceId) {
        self.agents.forget_reports(id)
    }

    fn forget_saved<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.forget_space_saved(self, id))
    }

    fn save_restored<'a>(
        &'a self,
        id: &'a SpaceId,
        agents: Vec<StoppedAgent>,
        last_sessions: Vec<LastSession>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.save_restored(self, id, agents, last_sessions))
    }

    fn save_last_session<'a>(
        &'a self,
        id: &'a SpaceId,
        last: LastSession,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.save_last_session(self, id, last))
    }

    fn idle_restores<'a>(
        &'a self,
        workspace_id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>> {
        Box::pin(self.agents.idle_restores(self, workspace_id))
    }

    fn restores_underway<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>> {
        Box::pin(async move { Ok(self.agents.restores_underway(id)) })
    }

    fn asleep_hold<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<shoal_protocol::model::HeldBy>>> {
        Box::pin(self.agents.asleep_hold(self, id))
    }

    fn agent_queue_entry<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<shoal_protocol::model::QueueEntry>>> {
        Box::pin(self.agents.agent_queue_entry(self, id))
    }

    fn note_interaction<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.note_interaction(self, selector))
    }

    fn record_user_interaction<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.record_user_interaction(self, caller, selector))
    }

    fn saved_executions<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Vec<ExecutionId>>> {
        Box::pin(async move {
            let saved = self.agents.saved_work(self, selector).await?;
            Ok(saved.agent_ids().cloned().collect())
        })
    }

    fn stop_space<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        request: StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.stop_space(self, selector, request))
    }

    fn stop_space_manually<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        acknowledge_unproven: bool,
        launches: QueuedLaunches,
    ) -> BoxFuture<'a, Result<StoppedSpace>> {
        Box::pin(
            self.agents
                .stop_space_manually(self, selector, acknowledge_unproven, launches),
        )
    }
}

impl shoal_spaces::daemon::Callers for Manager {
    fn agent_turn<'a>(
        &'a self,
        space: &'a Space,
        execution: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<(ExecutionId, Agent)>> {
        Box::pin(self.agents.agent_turn(space, execution))
    }

    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<CallerAgent>> {
        Box::pin(async move {
            let agent = self.agents.caller_agent(caller).await?;
            Some(CallerAgent {
                execution: agent.execution,
                name: agent.name,
                space_id: agent.space_id,
            })
        })
    }
}

impl shoal_spaces::daemon::Queue for Manager {
    fn agents_suspended(&self) -> bool {
        self.agents.agent_queue().suspended()
    }

    fn opening_readiness<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<Readiness>>> {
        Box::pin(self.agents.opening_readiness(self, id))
    }

    fn unstarted_launch<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<shoal_protocol::model::KeptLaunch>>> {
        Box::pin(self.agents.unstarted_launch(id))
    }

    fn keep_carried_launch<'a>(
        &'a self,
        id: &'a SpaceId,
        kept: shoal_protocol::model::KeptLaunch,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.keep_carried_launch(id, kept))
    }

    fn kept_runs<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<shoal_protocol::handed_runs::KeptRun>>> {
        Box::pin(self.agents.kept_runs(self, id))
    }

    fn keep_carried_runs<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: Vec<shoal_protocol::handed_runs::KeptRun>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.keep_carried_runs(self, id, runs))
    }

    fn tell_launch_failed<'a>(&'a self, id: &'a SpaceId, error: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.tell_launch_failed(self, id, error))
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
        Box::pin(self.agents.queue_start_agent(self, place, launch, follows))
    }

    fn queue_attach<'a>(
        &'a self,
        id: &'a QueueEntryId,
        space: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.queue_attach(self, id, space))
    }

    fn disk_holds_back_starts(&self) -> BoxFuture<'_, Result<bool>> {
        Box::pin(self.agents.disk_holds_back_starts(self))
    }

    fn end_handed_runs(&self, id: &SpaceId) {
        self.agents.end_handed_runs(id);
    }

    fn handed_runners(&self) -> Vec<shoal_protocol::processes::Identity> {
        self.agents.handed_runners()
    }

    fn space_blocker_target<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        named: &'a str,
    ) -> BoxFuture<'a, Result<shoal_daemon_base::blockers::Target>> {
        Box::pin(self.agents.space_blocker_target(self, repository, named))
    }

    fn check_blockers<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.check_blockers(self, repository, blockers))
    }

    fn claimed_blockers<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        pooled: (&'a SpaceId, u64),
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>> {
        Box::pin((self.agents).claimed_blockers(self, repository, pooled, blockers))
    }

    fn cleared_locally<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        kind: BlockerKind,
        target: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(self.agents.cleared_locally(self, repository, kind, target))
    }

    fn ensure_takes_worker<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.ensure_takes_worker(space))
    }

    fn queue_agent<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        launch: LaunchRequest,
        blockers: shoal_daemon_base::blockers::WorkerBlockers,
        pr: Option<ItemInput>,
    ) -> BoxFuture<'a, Result<QueueEntry>> {
        Box::pin(
            self.agents
                .queue_agent(self, workspace, launch, blockers, pr),
        )
    }

    fn start_converted_agent<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        restarting: Restarting,
        env: BTreeMap<String, String>,
    ) -> BoxFuture<'a, Result<Option<QueueEntry>>> {
        let Restarting {
            conversion,
            execution,
        } = restarting;
        Box::pin(async move {
            (self.agents)
                .start_converted_restore(self, workspace, (conversion, &execution), env)
                .await
        })
    }
}

impl shoal_spaces::daemon::Executions for Manager {
    fn lock_connections(&self) -> BoxFuture<'_, Box<dyn Send + '_>> {
        Box::pin(async move {
            let connections: Box<dyn Send + '_> =
                Box::new(self.agents.executions().connections().await);
            connections
        })
    }

    fn execution_connected<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, bool> {
        Box::pin(self.agents.executions().is_connected(id))
    }

    fn agent_wrappers(&self) -> BoxFuture<'_, Result<Vec<Identity>>> {
        Box::pin(self.agents.agent_wrappers())
    }

    fn annotate_stops<'a>(&'a self, executions: &'a mut [Execution]) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.annotate_stops(executions))
    }

    fn proxy_retry(&self, executions: &[Execution]) -> Option<ProxyRetry> {
        self.agents.proxy_retry(executions)
    }

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>> {
        Box::pin(self.agents.running_agents())
    }

    fn turn_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: &'a (dyn Fn(&RunningAgent) -> bool + Send + Sync),
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.agents.turn_ended(id, runs))
    }

    fn running_agent_workspaces(&self) -> BoxFuture<'_, Vec<SpaceId>> {
        Box::pin(self.agents.running_agent_workspaces())
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<shoal_store::tree::OwnAgents>> {
        Box::pin(self.agents.own_agents())
    }
}

impl shoal_spaces::daemon::Stops for Manager {
    fn forget_workspace_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.executions().forget_workspace(id))
    }

    fn forget_execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.forget_execution(self, id))
    }

    fn stop_executions<'a>(
        &'a self,
        id: &'a SpaceId,
        policy: StopPolicy,
        request: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.stop_executions(self, id, policy, request))
    }

    fn stop_space_agent_executions<'a>(
        &'a self,
        id: &'a SpaceId,
        request: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.stop_space_agent_executions(self, id, request))
    }

    fn cancel_removed_commands(&self, id: &SpaceId) {
        self.agents.cancel_removed_commands(id);
    }
}

impl shoal_spaces::daemon::Places for Manager {
    fn close_space_places<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.close_space_places(self, id, name))
    }

    fn relabel_space_session<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.relabel_space_session(id, name))
    }

    fn relabel_space_places<'a>(
        &'a self,
        id: &'a SpaceId,
        previous: &'a SpaceName,
        caller: &'a Caller,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.agents.relabel_space_places(self, id, previous, caller))
    }

    fn owned_places(
        &self,
        space: Option<SpaceId>,
    ) -> BoxFuture<'_, Result<Vec<(SpaceId, Origin)>>> {
        Box::pin(self.agents.owned_places(space))
    }

    fn take_chat_place<'a>(
        &'a self,
        chat: &'a SpaceId,
        place: Origin,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.take_chat_place(chat, place))
    }
}

impl shoal_spaces::daemon::Messages for Manager {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: crate::daemon::alerts::NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>> {
        Box::pin(self.agents.queue_alert(self, id, alert, for_user))
    }

    fn queue_agent_message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.queue_agent_message(self, id, kind, message))
    }
}
