//! Restarting a converted space's agent in the new place once its turn
//! ends, from a fork of its session, or handing the space's work over to
//! another agent tool.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::RunningAgent;
use crate::stops::HandoverHold;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};

use super::{
    Conversion, Pending,
    decide::{Effect, Event},
    handoff::Taking,
    pending::{Carrying, ConvertedChat, ToAgent, ToChat, ToWorkspace},
    record::ChatRow,
    steps::{Step, ToWorkspaceState},
};
use crate::protocol::operations::{Ended, Failure};
use crate::{
    agent::Agent,
    config::modes::ModeName,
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

/// From the hand-over until the agent's restart in the new place is queued,
/// or fails to be.
#[derive(Default)]
pub struct Relocating(std::sync::Mutex<std::collections::HashSet<SpaceId>>);

impl Relocating {
    /// Marked until the guard drops.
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
    /// The stop keeps them down until `shoal resume`, which keeps the chat a
    /// conversion makes of the workspace stopped too.
    pub holds: bool,
    /// The workspace goes, which drops the switch to another agent tool its
    /// conversion asked for.
    pub removes: bool,
}

/// The mode its agent goes on in, the row the chat had, the execution its
/// agent runs or ran as, and how it carries on.
struct Converted {
    mode: ModeName,
    chat: ChatRow,
    execution: ExecutionId,
    carrying: Carrying,
}

impl Spaces {
    /// A conversion whose step fails is logged and tried again by a later
    /// pass, and the others go on. Each runs under an operation guard, so
    /// an update waits for it. The hand-overs stay held until the new
    /// agent is admitted, so a stop of
    /// the workspace's agents, which takes them too, comes either before,
    /// and the relocation reads the conversion as that stop left it, or
    /// after the new agent runs, which it stops.
    pub async fn relocate_finished_turns(&self, daemon: &dyn Daemon) -> Result<()> {
        let converting = self.store.read(super::pending::all_conversions).await?;
        for id in converting.into_iter().map(|(id, _)| id) {
            let _operation = self.gates.operation().await;
            let handovers = &self.conversion_handovers;
            if let Err(error) = handovers.hold(self.relocate(daemon, &id)).await {
                log!("conversion of {id} not carried on: {error:#}");
            }
        }
        Ok(())
    }

    /// Reads the conversion again under the hand-overs, and carries out
    /// its next step once it is due.
    async fn relocate(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let space = id.clone();
        let conversion = (self.store)
            .read(move |db| super::pending::conversion(db, &space))
            .await?;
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
            _ => {
                self.hand_over_conversion(daemon, id, conversion.pending)
                    .await
            }
        }
        claim.release().await
    }

    /// Carries the agent or the work over to the new place, telling the
    /// user of a failure, which forgets the conversion.
    async fn hand_over_conversion(&self, daemon: &dyn Daemon, id: &SpaceId, pending: Pending) {
        // Attaches wait for the agent's next session while this moves it.
        let _moving = (pending.restarts_agent()).then(|| self.relocating.mark(id));
        let relocated = match pending.clone() {
            Pending::Workspace(ToWorkspace {
                mode,
                chat,
                execution,
                hook_failure,
                held,
                carrying,
                ..
            }) => {
                let converted = Converted {
                    mode,
                    chat: *chat,
                    execution,
                    carrying,
                };
                match (hook_failure, held) {
                    (Some(failure), _) => {
                        (self.stop_after_failed_hook(daemon, id, converted, &failure)).await
                    }
                    (None, true) => self.keep_held_agent(daemon, id, converted).await,
                    (None, false) => self.relocate_to_workspace(daemon, id, converted).await,
                }
            }
            Pending::Chat(ToChat {
                chat,
                held,
                carrying,
            }) => (self.relocate_to_chat(daemon, id, *chat, held, carrying)).await,
            Pending::Agent(ToAgent {
                execution,
                taking,
                held,
            }) => (self.switch_after_turn(daemon, id, &execution, *taking, held)).await,
        };
        if let Err(error) = relocated {
            self.report_failed_relocation(daemon, id, &pending, &error)
                .await;
        }
        // An agent kept down or not restarted no longer works its issues.
        let settled = FollowUps::call(FollowUp::SettleAgents(id.clone()));
        if let Err(error) = self.follow_up(daemon, settled).await {
            log!("agents of {id} not settled: {error:#}");
        }
    }

    /// Records the step `event` starts under a claim of this daemon run, as
    /// its decision moves the conversion there, and returns the claim, which
    /// the step holds until it ends, with the conversion as the step finds
    /// it. None when the decision starts another step than `expected`, or
    /// none, or the conversion went.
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

    /// The conversion's next step, once it is due: giving the chat back at
    /// once, or a hand-over once the agent ended its turn, or its process
    /// its run, and the new place is ready, which a new workspace is once
    /// its setup, or the repair of a setup that failed, is over.
    async fn step_due(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        conversion: &Conversion,
    ) -> Result<Option<Effect>> {
        let hand_over = |due: bool| due.then_some(Effect::HandOver);
        match (&conversion.step, &conversion.pending) {
            (Step::ToWorkspace(ToWorkspaceState::Undoing), _) => Ok(Some(Effect::GiveChatBack)),
            (Step::ToWorkspace(state), Pending::Workspace(ToWorkspace { preparation, .. })) => {
                // A stop's hand-over may have come before the preparation
                // ended, so it waits for that end.
                let prepared = *state == ToWorkspaceState::Prepared;
                let prepared = prepared || self.preparation_over(preparation.as_deref()).await;
                Ok(hand_over(self.hand_over_due(daemon, id, prepared).await?))
            }
            (_, Pending::Chat(ToChat { chat, .. })) => {
                let ran = |agent: &RunningAgent| agent.ran_as(&chat.execution);
                Ok(hand_over(daemon.executions().turn_ended(id, &ran).await?))
            }
            (_, Pending::Agent(ToAgent { execution, .. })) => {
                let ran = |agent: &RunningAgent| agent.ran_as(execution);
                Ok(hand_over(daemon.executions().turn_ended(id, &ran).await?))
            }
            // A record that is not its kind's is refused when read.
            (_, Pending::Workspace(_)) => Ok(None),
        }
    }

    /// Whether the hand-over of the space `id`'s agent to its workspace is
    /// due once it is `prepared`: the workspace is ready and the agent's
    /// turn ended. A setup that failed waits for its repair, which readies
    /// it.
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

    /// Whether the turn of the agent that runs for the space `id`, which a
    /// chat that became the workspace gave it, ended.
    async fn turn_ended(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        daemon
            .executions()
            .turn_ended(id, &|agent: &RunningAgent| agent.space_id == *id)
            .await
    }

    /// Post-setup hook included. One no longer followed ended long before.
    async fn preparation_over(&self, operation: Option<&str>) -> bool {
        let Some(operation) = operation else {
            return true;
        };
        self.operations.over(operation)
    }

    /// Kept beyond the operation's own record, which goes some time after it
    /// ends and with the daemon. A workspace without such a conversion keeps
    /// nothing.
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

    /// Runs because the post-setup hook failed with `failure`. Stops as a
    /// stop of the workspace's agents does, keeping what carries on for
    /// `shoal resume`, and tells the user. A hand-over that fails leaves the
    /// conversion pending, to try again.
    async fn stop_after_failed_hook(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        converted: Converted,
        failure: &str,
    ) -> Result<()> {
        if let Err(error) = self.hand_over(daemon, id, converted).await {
            log!("agent of {id} not handed over yet: {error:#}");
            return Ok(());
        }
        let workspace = self.workspace_by_id(id).await?;
        let (name, number) = (workspace.name, workspace.number);
        let message = format!(
            "The post-setup hook of {name} failed: {failure}; its agent stopped instead of restarting there, and shoal resume {number} continues it once the hook is repaired"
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

    /// Keeps the agent as [`Self::hand_over`] does, stopped for `shoal
    /// resume`, as the stop that held it asked. A hand-over that fails
    /// leaves the conversion pending, to try again.
    async fn keep_held_agent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        converted: Converted,
    ) -> Result<()> {
        if let Err(error) = self.hand_over(daemon, id, converted).await {
            log!("agent of {id} not handed over yet: {error:#}");
        }
        Ok(())
    }

    /// Keeps the agent as [`Self::hand_over`] does. A hand-over that fails
    /// leaves the agent running where it was and the conversion pending, to
    /// try again.
    async fn relocate_to_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        converted: Converted,
    ) -> Result<()> {
        let origin = match self.hand_over(daemon, id, converted).await {
            Ok(origin) => origin,
            Err(error) => {
                log!("agent of {id} not handed over yet: {error:#}");
                return Ok(());
            }
        };
        restore_workspace(
            (&self.paths, self.config.inherited()),
            id,
            origin.as_ref(),
            self.operations.fakes(),
        )
        .await
    }

    /// As [`Self::hand_off`] does, once the agent `execution` runs or ran
    /// ended its turn. Keeps it stopped when `held`.
    pub(super) async fn switch_after_turn(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        execution: &ExecutionId,
        taking: Taking,
        held: bool,
    ) -> Result<()> {
        let leaving = self.leaving_agent(id, execution).await?;
        self.hand_off(daemon, id, leaving, taking, held).await
    }

    /// Runs with the hand-overs held. A stop that keeps the agents down holds
    /// a conversion into a chat. The agent of a chat that became the
    /// workspace, which the stop finds nowhere else, is handed over to it,
    /// once its session is kept as the workspace's last session, which
    /// `shoal resume` continues. Returns whether it had such an agent. A
    /// stop within `handovers` held finds them held already.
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

    /// Call once the hand-overs are held. Hands the agent over under the
    /// claim of that step, which it records first.
    async fn settle_for_stop(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        stop: ConversionStop,
    ) -> Result<bool> {
        if stop.holds {
            self.hold_converting_agent(id).await?;
        }
        let space = id.to_owned();
        let pending = self
            .store
            .read(move |db| super::pending(db, &space))
            .await?;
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
                    carrying,
                    ..
                }),
            ..
        } = conversion
        else {
            // Only a conversion into a workspace hands its agent over here.
            claim.release().await?;
            return Ok(false);
        };
        // A removal keeps no copies for another agent tool, which never
        // takes over there.
        let carrying = match stop.removes {
            true => Carrying::default(),
            false => carrying,
        };
        let converted = Converted {
            mode,
            chat: *chat,
            execution,
            carrying,
        };
        self.hand_over(daemon, id, converted).await?;
        claim.release().await?;
        Ok(true)
    }

    /// As [`Self::stop_converting_agent`] does, within `handovers`.
    pub async fn hand_over_before_removal(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        handovers: HandoverHold,
    ) -> Result<()> {
        let space = id.to_owned();
        let pending = self
            .store
            .read(move |db| super::pending(db, &space))
            .await?;
        if let Some(Pending::Workspace(_)) = pending {
            let stop = ConversionStop {
                holds: false,
                removes: true,
            };
            self.stop_converting_agent(daemon, id, stop, handovers)
                .await?;
        }
        Ok(())
    }

    /// Keeps the chat the workspace becomes, or the agent tool that takes
    /// its work over, stopped, as a stop keeps that agent down until `shoal
    /// resume`.
    async fn hold_converting_agent(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        (self.store)
            .write(move |tx| super::pending::hold(tx, &id))
            .await
    }

    /// Keeps what carries on first, then stops the agent where it ran and
    /// forgets the conversion and the scope the agent carried there. What
    /// carries on is the agent's session as the workspace's last session
    /// under its execution, marked converted, or else the agent tool that
    /// takes the work over from copies of its sessions. It is saved before
    /// the conversion goes, so a failure leaves it to be tried again.
    /// Returns where the agent ran in a terminal host, when it ran in one.
    async fn hand_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        converted: Converted,
    ) -> Result<Option<Origin>> {
        let Converted {
            mode,
            chat,
            execution,
            carrying,
        } = converted;
        let leaving = self.leaving_agent(id, &execution).await?;
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        match (carrying.taking, leaving) {
            (Some(taking), leaving) => {
                let listed = self.copies_for_taking(daemon, id).await?;
                (self.save_taking(daemon, id, leaving, *taking, &listed)).await?;
            }
            (None, Some(leaving)) => {
                let forked = forked(leaving, mode, carrying.model, chat.narrowing());
                daemon.agents().save_last_session(id, forked).await?;
            }
            (None, None) => {}
        }
        // The workspace runs nothing else before the agent moves there.
        let request = crate::stops::StopRequest::conversion();
        (daemon.stops().stop_space_agent_executions(id, &request)).await?;
        let (space, token) = (id.to_owned(), chat.scope_token().cloned());
        let follow_ups = (self.store)
            .write(move |tx| super::record::relocated_chat(tx, &space, token.as_ref()))
            .await?;
        self.follow_up(daemon, follow_ups).await?;
        Ok(origin)
    }

    async fn copies_for_taking(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<super::handoff::Listed>> {
        let space = self.space(&SpaceSelector::id(id)).await?;
        self.copy_sessions(daemon, &space).await
    }

    /// With the session it continues.
    async fn converted_agent(&self, id: &SpaceId, chat: &ConvertedChat) -> Result<Leaving> {
        Ok(Leaving {
            agent: chat.agent.clone(),
            session: self.latest_session(id, &chat.execution).await?,
            execution: chat.execution.clone(),
            origin: chat.origin.clone(),
        })
    }

    /// The one that runs or ran as `execution`, with the session it
    /// continues, else the one the space saved last.
    async fn leaving_agent(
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

    /// With where it ran in a terminal host: as its execution records it
    /// while it runs, else as its last session kept it when it exited. None
    /// once neither does.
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

    /// The last session `execution` of the space `id` kept, if it kept one.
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

    /// Stops the agent, removes the worktree as `shoal rm` does, and restores
    /// the chat's agent in the repository's checkout through the agent
    /// queue. The agent continues the session it reported last, whether it
    /// still runs or exited, told what the space is now, or else the agent
    /// tool that takes its work over starts from copies of its sessions. A
    /// stop that `held` it leaves the chat for `shoal resume`.
    async fn relocate_to_chat(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        chat: ConvertedChat,
        held: bool,
        carrying: Carrying,
    ) -> Result<()> {
        // What leaves is read before the removal stops it.
        let (leaving, listed) = match &carrying.taking {
            Some(_) => (
                self.leaving_agent(id, &chat.execution).await?,
                self.copies_for_taking(daemon, id).await?,
            ),
            None => (Some(self.converted_agent(id, &chat).await?), Vec::new()),
        };
        self.convert_worktree_to_chat(daemon, id, &chat).await?;
        match (carrying.taking, leaving) {
            (Some(taking), leaving) => {
                (self.save_taking(daemon, id, leaving, *taking, &listed)).await?;
            }
            (None, Some(leaving)) => {
                let forked = forked(leaving, chat.mode.clone(), carrying.model, chat.narrowing);
                daemon.agents().save_last_session(id, forked).await?;
            }
            (None, None) => {}
        }
        if held {
            return Ok(());
        }
        let env = crate::terminal::detached_start_environment(
            chat.origin.as_ref(),
            self.config.inherited(),
        );
        let selector = shoal_protocol::space_names::SpaceSelector::id(id);
        (daemon
            .queue()
            .start_stopped_restore(&selector, &chat.execution, env)
            .await)
            .map(drop)
    }

    /// While the agent runs, the one it reported last, or else carried from
    /// the agent it restored. Otherwise as its last session kept it when it
    /// exited.
    async fn latest_session(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<AgentSessionId>> {
        let (records, query) = (self.records.clone(), execution.clone());
        let carried = (self.store)
            .read(move |db| records.saved().continued(db, &query))
            .await?;
        if let Some(session) = carried.session {
            return Ok(Some(session));
        }
        Ok(self
            .last_session_of(id, execution)
            .await?
            .and_then(|last| last.session))
    }

    /// Forgets the conversion, which is not tried again.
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
                "The agent of {name} did not restart in its new worktree: {error:#}; continue it with shoal resume {number}"
            ),
            Pending::Chat(_) if became_chat => {
                format!(
                    "{name} became a chat, whose agent did not restart: {error:#}; continue it with shoal resume {number}"
                )
            }
            Pending::Chat(_) => format!(
                "{name} did not become a chat: {error:#}; it stays a workspace, whose stopped agent shoal resume {number} continues"
            ),
            Pending::Agent(ToAgent { taking, .. }) => format!(
                "The work of {name} did not go over to {}: {error:#}; continue it with shoal resume {number}, or convert it again",
                taking.agent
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
}

/// `leaving` continues from a fork of its session in the space it
/// converted, in `mode` with `model` and the permissions `narrowing` gives
/// it.
fn forked(
    leaving: Leaving,
    mode: ModeName,
    model: crate::agent::ModelChoice,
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
        model,
        mode,
        narrowing,
    }
}

/// As `shoal resume` does, where the agent ran at `origin` or in a
/// background place.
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
