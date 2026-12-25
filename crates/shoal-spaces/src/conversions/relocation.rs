use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::RunningAgent;
use crate::stops::HandoverHold;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Selector;

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};

use super::{
    Conversion, Pending,
    decide::{Effect, Event, Follows},
    handoff::Taking,
    pending::{ConvertedChat, Restart, ToAgent, ToChat, ToDirectory, ToWorkspace},
    record::ChatRow,
    steps::{Step, ToWorkspaceState},
};
use crate::protocol::operations::{Ended, Failure};
use crate::{
    agent::Agent,
    config::{modes::ModeName, permissions::PermissionsConfig},
    execution::recovery::{LastSession, SavedValue},
    sessions::Origin,
    spaces::sessions::Leaving,
    state::WorkspaceState,
    {
        log,
        notifications::{About, AlertKind},
    },
};
use shoal_protocol::space_names::SpaceSelector;

#[derive(Default)]
pub struct Relocating(std::sync::Mutex<std::collections::HashSet<SpaceId>>);

impl Relocating {
    pub(crate) fn mark(&self, id: &SpaceId) -> RelocatingMark<'_> {
        self.0.lock().unwrap().insert(id.clone());
        RelocatingMark(self, id.clone())
    }

    pub fn contains(&self, id: &SpaceId) -> bool {
        self.0.lock().unwrap().contains(id)
    }
}

pub(crate) struct RelocatingMark<'a>(&'a Relocating, SpaceId);

impl Drop for RelocatingMark<'_> {
    fn drop(&mut self) {
        (self.0).0.lock().unwrap().remove(&self.1);
    }
}

#[derive(Clone, Copy)]
pub struct ConversionStop {
    pub holds: bool,
}

struct Converted {
    mode: ModeName,
    chat: ChatRow,
    execution: ExecutionId,
}

impl Spaces {
    /// A conversion whose step fails is logged and tried again by a later pass,
    /// and the others go on. Each runs under an operation guard, so an update
    /// waits for it. The hand-overs stay held until the new agent is admitted,
    /// so a stop of the workspace's agents, which takes them too, comes either
    /// before, and the relocation reads the conversion as that stop left it, or
    /// after the new agent runs, which it stops.
    pub async fn relocate_finished_turns(&self, daemon: &dyn Daemon) -> Result<()> {
        let converting = super::pending::all_conversions(&self.store.state())?;
        for id in converting.into_iter().map(|(id, _)| id) {
            let _operation = self.gates.operation().await;
            let handovers = &self.conversion_handovers;
            if let Err(error) = handovers.hold(self.relocate(daemon, &id)).await {
                log!("conversion of {id} not carried on: {error:#}");
            }
        }
        Ok(())
    }

    async fn relocate(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let conversion = super::pending::conversion(&self.store.state(), id)?;
        // A claimed one has a step running.
        let Some(conversion) = conversion.filter(|conversion| !conversion.claimed) else {
            return Ok(());
        };
        let Some(due) = self.step_due(daemon, id, &conversion).await? else {
            return Ok(());
        };
        // Read again once the turn ended, with the reports that change it,
        // its agent's sessions and its preparation's end, held off. A step
        // other than the one found due waits for the next pass's checks.
        let Some((claim, conversion)) = self.begin_step(id, Event::Proceed, due).await? else {
            return Ok(());
        };
        match conversion.step {
            Step::ToWorkspace(ToWorkspaceState::Undoing) => {
                self.give_chat_back(daemon, id, &conversion).await
            }
            _ => self.hand_over_conversion(daemon, id, conversion).await,
        }
        claim.release().await
    }

    async fn hand_over_conversion(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        conversion: Conversion,
    ) {
        let pending = conversion.pending;
        // Attaches wait for the agent's next session while this moves it.
        let _moving = (pending.restarts_agent()).then(|| self.relocating.mark(id));
        let relocated = async {
            if !conversion.step.restarts() {
                self.hand_over_pending(daemon, id, pending.clone()).await?;
            }
            self.restart_handed_over(daemon, id).await
        };
        match (relocated.await, &pending) {
            (Err(error), _) => {
                self.report_failed_relocation(daemon, id, &pending, &error)
                    .await;
            }
            (Ok(()), Pending::Directory(to)) => {
                if let Err(error) = self.release_left(daemon, id, to).await {
                    self.report_kept_worktree(daemon, id, to, &error).await;
                }
            }
            (Ok(()), _) => {}
        }
        // An agent kept down or not restarted no longer works its issues.
        let settled = FollowUps::call(FollowUp::SettleAgents(id.clone()));
        if let Err(error) = self.follow_up(daemon, settled).await {
            log!("agents of {id} not settled: {error:#}");
        }
    }

    async fn hand_over_pending(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        pending: Pending,
    ) -> Result<()> {
        match pending {
            Pending::Workspace(ToWorkspace {
                mode,
                chat,
                execution,
                ..
            }) => {
                let converted = Converted {
                    mode,
                    chat: *chat,
                    execution,
                };
                self.relocate_to_workspace(daemon, id, converted).await
            }
            Pending::Chat(to) => self.relocate_to_chat(daemon, id, to).await,
            Pending::Agent(ToAgent {
                execution, taking, ..
            }) => (self.switch_after_turn(daemon, id, &execution, *taking)).await,
            Pending::Directory(to) => self.move_directory(daemon, id, to).await,
        }
    }

    /// Safe to repeat after a crash: a restore of the space's agent that waits
    /// or runs already starts nothing more.
    pub(super) async fn restart_handed_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<()> {
        let Some((pending, present)) = self.restart_due(id).await? else {
            return Ok(());
        };
        let follows = super::decide::follows(&pending, present);
        self.carry_out_restart(daemon, id, follows, pending).await?;
        let space = id.to_owned();
        (self.store)
            .write(move |tx| super::pending::forget(tx, &space))
            .await
    }

    async fn carry_out_restart(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        follows: Follows,
        pending: Pending,
    ) -> Result<()> {
        match (follows, pending) {
            (Follows::Restarted, _) => Ok(()),
            (follows, Pending::Chat(to)) => {
                let restarts = follows == Follows::Restart;
                self.restart_in_chat(daemon, id, to, restarts).await
            }
            (Follows::Restart, Pending::Workspace(to)) => {
                (self.restart_in_workspace(id, recorded(to.restart.as_deref())?)).await
            }
            (
                Follows::TellHookFailure,
                Pending::Workspace(ToWorkspace {
                    hook_failure: Some(failure),
                    ..
                }),
            ) => self.tell_failed_hook(daemon, id, &failure).await,
            (Follows::Restart, Pending::Agent(to)) => {
                (self.queue_restart(daemon, id, recorded(to.restart.as_deref())?)).await
            }
            (Follows::Restart, Pending::Directory(to)) => {
                (self.queue_restart(daemon, id, recorded(to.restart.as_deref())?)).await
            }
            (Follows::KeepStopped | Follows::TellHookFailure, _) => Ok(()),
        }
    }

    async fn restart_due(&self, id: &SpaceId) -> Result<Option<(Pending, bool)>> {
        let state = self.store.state();
        let conversion = super::pending::conversion(&state, id)?;
        let Some(conversion) = conversion.filter(|conversion| conversion.step.restarts()) else {
            return Ok(None);
        };
        let queued = self.records.queue().queued_agent(&state, id).is_some();
        let runs = !self
            .records
            .executions()
            .running_agents(&state, id)?
            .is_empty();
        Ok(Some((conversion.pending, queued || runs)))
    }

    pub(super) async fn begin_step(
        &self,
        id: &SpaceId,
        event: Event<'static>,
        expected: Effect,
    ) -> Result<Option<(Claim, Conversion)>> {
        let space = id.clone();
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [id.as_str()]);
        (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                super::pending::begin_step(tx, &space, (&event, expected), claim)
            })
            .await
    }

    async fn step_due(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        conversion: &Conversion,
    ) -> Result<Option<Effect>> {
        let hand_over = |due: bool| due.then_some(Effect::HandOver);
        match (&conversion.step, &conversion.pending) {
            (step, _) if step.restarts() => Ok(Some(Effect::Restart)),
            (Step::ToWorkspace(ToWorkspaceState::Undoing), _) => Ok(Some(Effect::GiveChatBack)),
            (Step::ToWorkspace(state), Pending::Workspace(ToWorkspace { preparation, .. })) => {
                // A stop's hand-over may have come before the preparation
                // ended, so it waits for that end.
                let prepared = *state == ToWorkspaceState::Prepared;
                let prepared = prepared || self.preparation_over(id, preparation.as_deref());
                Ok(hand_over(self.hand_over_due(daemon, id, prepared).await?))
            }
            (_, Pending::Chat(ToChat { chat, .. })) => {
                let ran = |agent: &RunningAgent| agent.ran_as(&chat.execution);
                Ok(hand_over(daemon.executions().turn_ended(id, &ran).await?))
            }
            (_, Pending::Agent(ToAgent { execution, .. }))
            | (_, Pending::Directory(ToDirectory { execution, .. })) => {
                let ran = |agent: &RunningAgent| agent.ran_as(execution);
                Ok(hand_over(daemon.executions().turn_ended(id, &ran).await?))
            }
            // A record that is not its kind's is refused when read.
            (_, Pending::Workspace(_)) => Ok(None),
        }
    }

    async fn hand_over_due(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        prepared: bool,
    ) -> Result<bool> {
        let workspace = self.workspace_by_id(id).await?;
        if workspace.state != WorkspaceState::Ready || !prepared {
            return Ok(false);
        }
        self.turn_ended(daemon, id).await
    }

    async fn turn_ended(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        daemon
            .executions()
            .turn_ended(id, &|agent: &RunningAgent| agent.space_id == *id)
            .await
    }

    /// A preparation no longer followed ended long before, unless a restart cut
    /// it off, which keeps its record until the daemon that resumes it ends it.
    fn preparation_over(&self, id: &SpaceId, operation: Option<&str>) -> bool {
        let Some(operation) = operation else {
            return true;
        };
        self.operations.over(operation) && !self.preparation_recorded(id)
    }

    /// Kept beyond the operation's own record, which goes some time after it
    /// ends and with the daemon.
    pub async fn keep_preparation_end(&self, id: &SpaceId, operation: &str, ended: &Ended) {
        let hook_failure = match ended {
            Ended::Failed(Failure::HookFailed { message }) => Some(message.clone()),
            _ => None,
        };
        let (space, operation) = (id.to_owned(), operation.to_owned());
        let kept = (self.store).write(move |tx| {
            super::pending::record_prepared(tx, &space, &operation, hook_failure.as_deref())
        });
        // Under the hand-overs, so no relocation acts on the end it misses.
        if let Err(error) = self.conversion_handovers.hold(kept).await {
            log!("preparation end of {id} not kept: {error:#}");
        }
    }

    async fn tell_failed_hook(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        failure: &str,
    ) -> Result<()> {
        let workspace = self.workspace_by_id(id).await?;
        let (name, number) = (workspace.name, workspace.number);
        let message = format!(
            "The post-setup hook of {name} failed: {failure}; its agent stopped instead of restarting there, and shoal resume {number} continues it once the hook is repaired",
            number = Selector::from(number)
        );
        let about = About::space(&name, id);
        (daemon.coordination().notify_about(
            daemon.coordination_daemon(),
            about,
            AlertKind::RecoveryBlocked,
            message,
        ))
        .await;
        Ok(())
    }

    /// A hand-over that fails leaves the agent running where it was and the
    /// conversion pending, to try again.
    async fn relocate_to_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        converted: Converted,
    ) -> Result<()> {
        if let Err(error) = self.hand_over(daemon, id, converted, true).await {
            log!("agent of {id} not handed over yet: {error:#}");
        }
        Ok(())
    }

    async fn restart_in_workspace(&self, id: &SpaceId, restart: &Restart) -> Result<()> {
        restore_workspace(
            (&self.paths, self.config.inherited()),
            id,
            restart.origin.as_ref(),
            self.operations.fakes(),
        )
        .await
    }

    pub(super) async fn switch_after_turn(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        execution: &ExecutionId,
        taking: Taking,
    ) -> Result<()> {
        let leaving = self.leaving_agent(id, execution).await?;
        self.hand_off(daemon, id, leaving, taking).await
    }

    async fn queue_restart(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        restart: &Restart,
    ) -> Result<()> {
        let env = crate::terminal::detached_start_environment(
            restart.origin.as_ref(),
            self.config.inherited(),
        );
        let selector = SpaceSelector::id(id);
        (daemon
            .queue()
            .start_stopped_restore(&selector, &restart.execution, env)
            .await)
            .map(drop)
    }

    /// Runs with the hand-overs held. A stop within `handovers` held finds them
    /// held already.
    pub async fn stop_converting_agent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        stop: ConversionStop,
        handovers: HandoverHold,
    ) -> Result<bool> {
        let settled = self.settle_for_stop(daemon, id, stop);
        match handovers {
            HandoverHold::Held => settled.await,
            HandoverHold::Free => self.conversion_handovers.hold(settled).await,
        }
    }

    /// Call once the hand-overs are held.
    async fn settle_for_stop(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        stop: ConversionStop,
    ) -> Result<bool> {
        if stop.holds {
            self.hold_converting_agent(id).await?;
        }
        let pending = super::pending(&self.store.state(), id)?;
        if !matches!(pending, Some(Pending::Workspace(_))) {
            return Ok(false);
        }
        let begun = self.begin_step(id, Event::Proceed, Effect::HandOver);
        let Some((claim, conversion)) = begun.await? else {
            return Ok(false);
        };
        let Conversion {
            step: Step::ToWorkspace(ToWorkspaceState::HandingOver),
            pending:
                Pending::Workspace(ToWorkspace {
                    mode,
                    chat,
                    execution,
                    ..
                }),
            ..
        } = conversion
        else {
            // Only a conversion into a workspace hands its agent over here.
            claim.release().await?;
            return Ok(false);
        };
        let converted = Converted {
            mode,
            chat: *chat,
            execution,
        };
        self.hand_over(daemon, id, converted, false).await?;
        claim.release().await?;
        Ok(true)
    }

    pub async fn hand_over_before_removal(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        handovers: HandoverHold,
    ) -> Result<()> {
        let pending = super::pending(&self.store.state(), id)?;
        if let Some(Pending::Workspace(_)) = pending {
            let stop = ConversionStop { holds: false };
            self.stop_converting_agent(daemon, id, stop, handovers)
                .await?;
        }
        Ok(())
    }

    async fn hold_converting_agent(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        (self.store)
            .write(move |tx| super::pending::hold(tx, &id))
            .await
    }

    /// What carries on is saved before the conversion moves on, so a failure
    /// leaves it to be tried again.
    async fn hand_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        converted: Converted,
        restarts: bool,
    ) -> Result<()> {
        let Converted {
            mode,
            chat,
            execution,
        } = converted;
        let leaving = self.leaving_agent(id, &execution).await?;
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        let saved = (self.save_forked(daemon, id, leaving, (mode, chat.narrowing()))).await?;
        // The workspace runs nothing else before the agent moves there.
        let request = crate::stops::StopRequest::conversion();
        (daemon.stops().stop_space_agent_executions(id, &request)).await?;
        let restart = restarts.then(|| Restart {
            execution: saved.unwrap_or(execution),
            origin,
        });
        let (space, token) = (id.to_owned(), chat.scope_token().cloned());
        let follow_ups = (self.store)
            .write(move |tx| {
                super::record::relocated_chat(tx, &space, token.as_ref(), restart.as_ref())
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    pub(super) async fn save_forked(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        leaving: Option<Leaving>,
        (mode, narrowing): (ModeName, PermissionsConfig),
    ) -> Result<Option<ExecutionId>> {
        let Some(leaving) = leaving else {
            return Ok(None);
        };
        let saved = leaving.execution.clone();
        daemon
            .agents()
            .save_last_session(id, forked(leaving, mode, narrowing))
            .await?;
        Ok(Some(saved))
    }

    async fn converted_agent(&self, id: &SpaceId, chat: &ConvertedChat) -> Result<Leaving> {
        Ok(Leaving {
            agent: chat.agent.clone(),
            session: self.latest_session(id, &chat.execution).await?,
            execution: chat.execution.clone(),
            origin: chat.origin.clone(),
        })
    }

    pub(super) async fn leaving_agent(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<Leaving>> {
        let Some((agent, origin)) = self.converting_agent(id, execution).await? else {
            return Ok(crate::spaces::sessions::newest_saved(
                &self.saved_entries(id).await?,
            ));
        };
        Ok(Some(Leaving {
            agent,
            session: self.latest_session(id, execution).await?,
            execution: execution.clone(),
            origin,
        }))
    }

    async fn converting_agent(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<(Agent, Option<Origin>)>> {
        let executions = self.workspace_executions(id).await?;
        let running = (executions.into_iter()).find(|recorded| recorded.id == *execution);
        if let Some(recorded) = running
            && let Some(agent) = recorded.agent
        {
            return Ok(Some((agent, recorded.origin)));
        }
        let last = self.last_session_of(id, execution).await?;
        Ok(last.map(|last| (last.agent, last.origin)))
    }

    async fn last_session_of(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<LastSession>> {
        let saved = self.saved_entries(id).await?;
        Ok(saved.into_iter().find_map(|entry| match entry.value {
            SavedValue::LastSession(last) if entry.execution == *execution => Some(*last),
            _ => None,
        }))
    }

    async fn relocate_to_chat(&self, daemon: &dyn Daemon, id: &SpaceId, to: ToChat) -> Result<()> {
        let leaving = Some(self.converted_agent(id, &to.chat).await?);
        let space = id.to_owned();
        (self.store)
            .write(move |tx| super::pending::record_leaving(tx, &space, leaving.as_ref()))
            .await?;
        self.convert_worktree_to_chat(daemon, id, &to.chat).await?;
        Ok(())
    }

    async fn restart_in_chat(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        to: ToChat,
        restarts: bool,
    ) -> Result<()> {
        let ToChat { chat, leaving, .. } = to;
        let leaving = leaving.map(|leaving| *leaving);
        let carried_on = (chat.mode.clone(), chat.narrowing);
        self.save_forked(daemon, id, leaving, carried_on).await?;
        if !restarts {
            return Ok(());
        }
        let restart = Restart {
            execution: chat.execution,
            origin: chat.origin,
        };
        self.queue_restart(daemon, id, &restart).await
    }

    async fn latest_session(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<AgentSessionId>> {
        let (records, query) = (self.records.clone(), execution.clone());
        let carried = records.saved().continued(&self.store.state(), &query);
        if let Some(session) = carried.session {
            return Ok(Some(session));
        }
        let last = self.last_session_of(id, execution).await?;
        if let Some(session) = last.and_then(|last| last.session) {
            return Ok(Some(session));
        }
        let saved = self.saved_entries(id).await?;
        Ok((saved.into_iter())
            .filter(|entry| entry.execution == *execution)
            .find_map(|entry| match entry.value {
                SavedValue::Stopped(record) => record.session,
                _ => None,
            }))
    }

    async fn report_failed_relocation(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        pending: &Pending,
        error: &anyhow::Error,
    ) {
        log!("space {id} not relocated: {error:#}");
        let space = id.to_owned();
        if let Err(error) = self
            .store
            .write(move |db| super::pending::forget(db, &space))
            .await
        {
            log!("conversion of {id} not forgotten: {error:#}");
        }
        // The hints select the space by its number, which it keeps as the
        // other kind, since names select nothing.
        let (name, number) = match self
            .space(&shoal_protocol::space_names::SpaceSelector::id(id))
            .await
        {
            Ok(space) => (space.name.clone(), space.number),
            Err(_) => return,
        };
        let found = self.find_space(id).await;
        let became_chat =
            found.is_ok_and(|space| space.is_some_and(|space| space.worktree().is_none()));
        let message = match pending {
            Pending::Workspace(_) => format!(
                "The agent of {name} did not restart in its new worktree: {error:#}; continue it with shoal resume {number}",
                number = Selector::from(number)
            ),
            Pending::Chat(_) if became_chat => {
                format!(
                    "{name} became a chat, whose agent did not restart: {error:#}; continue it with shoal resume {number}",
                    number = Selector::from(number)
                )
            }
            Pending::Chat(_) => format!(
                "{name} did not become a chat: {error:#}; it stays a workspace, whose stopped agent shoal resume {number} continues",
                number = Selector::from(number)
            ),
            Pending::Agent(ToAgent { taking, .. }) => format!(
                "The work of {name} did not go over to {}: {error:#}; continue it with shoal resume {number}, or convert it again",
                taking.agent,
                number = Selector::from(number)
            ),
            Pending::Directory(_) => format!(
                "The agent of {name} stopped to change its directory and did not continue: {error:#}; continue it with shoal resume {number}",
                number = Selector::from(number)
            ),
        };
        daemon
            .coordination()
            .notify_about(
                daemon.coordination_daemon(),
                About::space(&name, id),
                AlertKind::RecoveryBlocked,
                message,
            )
            .await;
    }

    /// The space moved out of the worktree it releases, whose release then
    /// failed, so the space still keeps it.
    async fn report_kept_worktree(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        to: &ToDirectory,
        error: &anyhow::Error,
    ) {
        log!("space {id} kept the worktree it left: {error:#}");
        let Some(left) = &to.releasing else {
            return;
        };
        let Ok(space) = self.space(&SpaceSelector::id(id)).await else {
            return;
        };
        let worktrees =
            crate::accesses::records::worktrees(&self.store.state(), std::slice::from_ref(left));
        let Some(worktree) = worktrees.first() else {
            return;
        };
        let message = format!(
            "{name} moved out of {label}, whose release failed: {error:#}; it keeps its access to {label} until shoal worktree release w{worktree} -s {number} lets it go",
            name = space.name,
            label = worktree.label(),
            worktree = worktree.number,
            number = Selector::from(space.number)
        );
        daemon
            .coordination()
            .notify_about(
                daemon.coordination_daemon(),
                About::space(&space.name, id),
                AlertKind::RemovalFailed,
                message,
            )
            .await;
    }
}

fn recorded(restart: Option<&Restart>) -> Result<&Restart> {
    restart.ok_or_else(|| anyhow::anyhow!("the hand-over recorded no restart"))
}

fn forked(
    leaving: Leaving,
    mode: ModeName,
    narrowing: crate::config::permissions::PermissionsConfig,
) -> LastSession {
    LastSession {
        execution: leaving.execution,
        agent: leaving.agent,
        session: leaving.session,
        moved: false,
        copied: None,
        converted: true,
        handoff: None,
        origin: leaving.origin,
        stop: None,
        turn: None,
        model: Default::default(),
        mode,
        narrowing,
    }
}

async fn restore_workspace(
    (paths, inherited): (&crate::paths::Paths, &shoal_core::env::Environment),
    id: &SpaceId,
    origin: Option<&Origin>,
    fake: bool,
) -> Result<()> {
    use std::process::Stdio;

    #[cfg(any(test, feature = "test-support"))]
    if fake {
        fake::restore(paths, id);
        return Ok(());
    }
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = fake;

    let mut argv = crate::workers::shoal_argv(paths)?;
    argv.extend(["resume".into(), id.to_string().into()]);
    let env = crate::terminal::detached_start_environment(origin, inherited);
    let mut command = crate::workers::detached_command(&argv);
    crate::terminal::apply_start_environment(command.as_std_mut(), &env);
    let output = command
        .current_dir(&paths.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await;
    shoal_subprocess::checked_output("shoal resume", output)?;
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub mod fake;
