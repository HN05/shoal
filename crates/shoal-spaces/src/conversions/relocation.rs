use crate::Spaces;
use crate::daemon::{Daemon, Restarting};
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::Workspace;
use crate::stops::{HandoverAuthority, HandoverHold};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Selector;
use shoal_store::operations::OperationId;

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};

use super::{
    Conversion, Pending,
    decide::{Effect, Event, Follows},
    handoff::{Continues, Taking, brief},
    pending::{ConvertedChat, Restart, ToAgent, ToChat, ToDirectory, ToWorkspace},
    record::ChatRow,
    steps::{Step, ToWorkspaceState},
};
use crate::{
    config::{modes::ModeName, permissions::PermissionsConfig},
    execution::recovery::{HandoffBrief, LastSession, RestartBrief},
    spaces::sessions::{Leaving, Untold, newest_saved, saved_of},
    {
        log,
        notifications::{About, AlertKind},
    },
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

struct Converted {
    mode: ModeName,
    chat: ChatRow,
    execution: ExecutionId,
}

impl Spaces {
    /// Carries each conversion on that is due, as one round of the daemon's
    /// tasks does.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn relocate_finished_turns(&self, daemon: &dyn Daemon) -> Result<()> {
        let converting = self.converting_spaces()?;
        let relocating = (converting.iter()).map(|id| self.relocate_finished_turn(daemon, id));
        futures_util::future::join_all(relocating).await;
        Ok(())
    }

    pub fn converting_spaces(&self) -> Result<Vec<SpaceId>> {
        let converting = super::pending::all_conversions(&self.store.state())?;
        Ok(converting.into_iter().map(|(id, _)| id).collect())
    }

    /// A step that fails is logged and tried again by a later pass. It runs
    /// under an operation guard, so an update waits for it.
    pub async fn relocate_finished_turn(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let _operation = self.gates.operation().await;
        if let Err(error) = self.relocate(daemon, id).await {
            log!("conversion of {id} not carried on: {error:#}");
        }
    }

    async fn relocate(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        // Checked before the hand-over is claimed too, so a conversion that
        // waits claims nothing.
        if self.conversion_due(daemon, id).await?.is_none() {
            return Ok(());
        }
        // Held until the new agent is admitted, so a stop of the space comes
        // either before, and this reads the conversion as that stop left it,
        // or after the new agent runs, which it stops.
        let handover = self.claims.handovers([id]).await?;
        let Some(due) = self.conversion_due(daemon, id).await? else {
            return handover.release().await;
        };
        // Read again once the turn ended, with the reports that change it,
        // its agent's sessions and its preparation's end, held off. A step
        // other than the one found due waits for the next pass's checks.
        let Some((claim, conversion)) = self.begin_step(id, Event::Proceed, due).await? else {
            return handover.release().await;
        };
        let left = match conversion.step {
            Step::ToWorkspace(ToWorkspaceState::Undoing) => {
                self.give_chat_back(daemon, id, &conversion).await;
                None
            }
            _ => {
                let authority = handover.authority();
                (self.hand_over_conversion(daemon, id, conversion, authority)).await
            }
        };
        handover.release().await?;
        // Without the hand-over, since the worktree's removal may stop other
        // spaces.
        if let Some(to) = left
            && let Err(error) = self.release_left(daemon, id, &to).await
        {
            self.report_kept_worktree(daemon, id, &to, &error).await;
        }
        claim.release().await
    }

    async fn conversion_due(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<Effect>> {
        let conversion = super::pending::conversion(&self.store.state(), id)?;
        // A claimed one has a step running.
        match conversion.filter(|conversion| !conversion.claimed) {
            Some(conversion) => self.step_due(daemon, id, &conversion).await,
            None => Ok(None),
        }
    }

    /// Returns the move of a space that left a worktree it releases.
    async fn hand_over_conversion(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        conversion: Conversion,
        handover: HandoverAuthority,
    ) -> Option<ToDirectory> {
        let pending = conversion.pending;
        // Attaches wait for the agent's next session while this moves it.
        let _moving = (pending.restarts_agent()).then(|| self.relocating.mark(id));
        let relocated = async {
            if !conversion.step.restarts() {
                (self.hand_over_pending(daemon, id, pending.clone(), handover)).await?;
            }
            self.restart_handed_over(daemon, id).await
        };
        let left = match (relocated.await, pending) {
            (Err(error), pending) => {
                self.report_failed_relocation(daemon, id, &pending, &error)
                    .await;
                None
            }
            (Ok(()), Pending::Directory(to)) => Some(to),
            (Ok(()), _) => None,
        };
        // An agent kept down or not restarted no longer works its issues.
        let settled = FollowUps::call(FollowUp::SettleAgents(id.clone()));
        if let Err(error) = self.follow_up(daemon, settled).await {
            log!("agents of {id} not settled: {error:#}");
        }
        left
    }

    async fn hand_over_pending(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        pending: Pending,
        handover: HandoverAuthority,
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
            Pending::Chat(to) => self.relocate_to_chat(daemon, id, to, handover).await,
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
        let Some((conversion, present)) = self.restart_due(id).await? else {
            return Ok(());
        };
        let follows = super::decide::follows(&conversion.pending, present);
        self.carry_out_restart(daemon, id, follows, conversion)
            .await?;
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
        conversion: Conversion,
    ) -> Result<()> {
        let operation = conversion.id;
        match (follows, conversion.pending) {
            (Follows::Restarted, _) => Ok(()),
            (follows, Pending::Chat(to)) => {
                let restarts = follows == Follows::Restart;
                (self.restart_in_chat(daemon, (id, operation), to, restarts)).await
            }
            (
                Follows::TellHookFailure,
                Pending::Workspace(ToWorkspace {
                    hook_failure: Some(failure),
                    ..
                }),
            ) => self.tell_failed_hook(daemon, id, &failure).await,
            (Follows::Restart, pending) => {
                let restart = recorded(pending.restart())?;
                self.queue_restart(daemon, (id, operation), restart).await
            }
            (Follows::KeepStopped | Follows::TellHookFailure, _) => Ok(()),
        }
    }

    async fn restart_due(&self, id: &SpaceId) -> Result<Option<(Conversion, bool)>> {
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
        Ok(Some((conversion, queued || runs)))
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
        let effect = match conversion.step {
            step if step.restarts() => Effect::Restart,
            Step::ToWorkspace(ToWorkspaceState::Undoing) => Effect::GiveChatBack,
            _ => Effect::HandOver,
        };
        let waits = self.conversion_waits(daemon, id, conversion).await?;
        Ok(waits.is_none().then_some(effect))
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

    /// The queue refuses a restart the conversion no longer makes, as once a
    /// stop held its agent, in the write that queues it.
    async fn queue_restart(
        &self,
        daemon: &dyn Daemon,
        (id, conversion): (&SpaceId, OperationId),
        restart: &Restart,
    ) -> Result<()> {
        let env = crate::terminal::detached_start_environment(
            restart.origin.as_ref(),
            self.config.inherited(),
        );
        let selector = SpaceSelector::id(id);
        let restarting = Restarting {
            conversion,
            execution: restart.execution.clone(),
        };
        let queued = (daemon.queue()).start_converted_agent(&selector, restarting, env);
        if queued.await?.is_none() {
            log!("agent of {id} stays stopped: its conversion no longer restarts it");
        }
        Ok(())
    }

    /// Before a stop claims the hand-over of the space `id`: keeps the agent
    /// down until `shoal resume` when the stop `holds` it, so that whatever
    /// carries the conversion on reads it, and waits until a worktree being
    /// made for the space exists or failed.
    pub async fn begin_converting_stop(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        holds: bool,
    ) -> Result<()> {
        if holds {
            self.hold_converting_agent(id).await?;
        }
        self.settle_converted_creation(daemon, id).await
    }

    /// A worktree that fails gives the chat back, so the agent hands over
    /// only once the creation ended, which no longer waits for a seed.
    async fn settle_converted_creation(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let Some(workspace) = self.converted_creation(id).await? else {
            return Ok(());
        };
        self.end_creation(daemon, &workspace).await
    }

    /// The workspace whose worktree the conversion of the space `id` makes, or
    /// left unmade when the daemon exited.
    async fn converted_creation(&self, id: &SpaceId) -> Result<Option<Workspace>> {
        let conversion = super::pending::conversion(&self.store.state(), id)?;
        let creates = conversion.is_some_and(|conversion| {
            conversion.step == Step::ToWorkspace(ToWorkspaceState::Creating)
        });
        Ok((self.find_space(id).await?)
            .filter(|_| creates)
            .and_then(|space| space.to_workspace()))
    }

    pub async fn makes_converted_worktree(&self, id: &SpaceId) -> Result<bool> {
        let Some(workspace) = self.converted_creation(id).await? else {
            return Ok(false);
        };
        let worktree = workspace.repository.worktree.id;
        (self.claims)
            .is_claimed(ClaimKind::Creation, worktree.as_str())
            .await
    }

    /// Hands over the agent of a chat that became the workspace `id` and
    /// keeps it stopped there; whether one was. The caller claims the space's
    /// hand-over.
    pub async fn stop_converting_agent(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if !self.becomes_workspace(id)? {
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

    fn becomes_workspace(&self, id: &SpaceId) -> Result<bool> {
        let pending = super::pending(&self.store.state(), id)?;
        Ok(matches!(pending, Some(Pending::Workspace(_))))
    }

    pub async fn hand_over_before_removal(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        handovers: HandoverHold,
    ) -> Result<()> {
        if !self.becomes_workspace(id)? {
            return Ok(());
        }
        let claimed = self.claims.handover_within(id, handovers).await?;
        self.stop_converting_agent(daemon, id).await?;
        match claimed {
            Some(claimed) => claimed.release().await,
            None => Ok(()),
        }
    }

    pub async fn hold_converting_agent(&self, id: &SpaceId) -> Result<()> {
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
        let space = self.space(&SpaceSelector::id(id)).await?;
        daemon
            .agents()
            .save_last_session(id, forked(&space.name, leaving, mode, narrowing))
            .await?;
        Ok(Some(saved))
    }

    async fn converted_agent(&self, id: &SpaceId, chat: &ConvertedChat) -> Result<Leaving> {
        let saved = saved_of(&self.saved_entries(id).await?, &chat.execution);
        Ok(Leaving {
            agent: chat.agent.clone(),
            session: self.latest_session(&chat.execution, saved.as_ref()),
            execution: chat.execution.clone(),
            origin: chat.origin.clone(),
            model: match self.running_as(id, &chat.execution).await? {
                Some(running) => running.model,
                None => (saved.as_ref())
                    .map(|saved| saved.model.clone())
                    .unwrap_or_default(),
            },
            restart: self.restart_brief(&chat.execution, saved.as_ref()),
            untold: saved.and_then(|saved| saved.untold),
        })
    }

    pub(super) async fn leaving_agent(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<Leaving>> {
        let entries = self.saved_entries(id).await?;
        let saved = saved_of(&entries, execution);
        let Some(running) = self.running_as(id, execution).await? else {
            let saved = saved.map(|saved| Leaving {
                session: self.latest_session(execution, Some(&saved)),
                restart: self.restart_brief(execution, Some(&saved)),
                ..saved
            });
            return Ok(saved.or_else(|| newest_saved(&entries)));
        };
        Ok(running.agent.map(|agent| Leaving {
            agent,
            session: self.latest_session(execution, saved.as_ref()),
            execution: execution.clone(),
            origin: running.origin,
            model: running.model,
            restart: self.restart_brief(execution, saved.as_ref()),
            untold: saved.and_then(|saved| saved.untold),
        }))
    }

    /// The agent's execution, while the space still records it.
    async fn running_as(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<crate::model::Execution>> {
        let executions = self.workspace_executions(id).await?;
        Ok((executions.into_iter())
            .find(|recorded| recorded.id == *execution && recorded.agent.is_some()))
    }

    async fn relocate_to_chat(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        to: ToChat,
        handover: HandoverAuthority,
    ) -> Result<()> {
        let leaving = Some(self.converted_agent(id, &to.chat).await?);
        let space = id.to_owned();
        (self.store)
            .write(move |tx| super::pending::record_leaving(tx, &space, leaving.as_ref()))
            .await?;
        let handovers = HandoverHold::Within(handover);
        (self.convert_worktree_to_chat(daemon, id, &to.chat, handovers)).await?;
        Ok(())
    }

    async fn restart_in_chat(
        &self,
        daemon: &dyn Daemon,
        (id, conversion): (&SpaceId, OperationId),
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
        (self.queue_restart(daemon, (id, conversion), &restart)).await
    }

    fn latest_session(
        &self,
        execution: &ExecutionId,
        saved: Option<&Leaving>,
    ) -> Option<AgentSessionId> {
        let carried = (self.records.saved()).continued(&self.store.state(), execution);
        (carried.session).or_else(|| saved.and_then(|saved| saved.session.clone()))
    }

    fn restart_brief(
        &self,
        execution: &ExecutionId,
        saved: Option<&Leaving>,
    ) -> Option<RestartBrief> {
        let carried = (self.records.saved()).continued(&self.store.state(), execution);
        (carried.restart).or_else(|| saved.and_then(|saved| saved.restart.clone()))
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
                    "{name} left its worktree, but its agent did not restart: {error:#}; continue it with shoal resume {number}",
                    number = Selector::from(number)
                )
            }
            Pending::Chat(_) => format!(
                "{name} did not leave its worktree: {error:#}; it stays there, and its stopped agent shoal resume {number} continues",
                number = Selector::from(number)
            ),
            Pending::Agent(ToAgent { taking, .. })
                if matches!(taking.continues, Some(Continues::Leaves(_))) =>
            {
                format!(
                    "{name} did not change to the {} mode: {error:#}; continue its agent with shoal resume {number}, or convert it again",
                    taking.mode,
                    number = Selector::from(number)
                )
            }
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

/// The agent in its new place, still to be told what it was not told before.
fn forked(
    space: &SpaceName,
    leaving: Leaving,
    mode: ModeName,
    narrowing: PermissionsConfig,
) -> LastSession {
    LastSession {
        converted: leaving.forks(),
        restart: leaving.restart,
        execution: leaving.execution,
        agent: leaving.agent,
        session: leaving.session,
        moved: false,
        copied: None,
        handoff: (leaving.untold).map(|untold| still_told(space, untold, &mode)),
        origin: leaving.origin,
        stop: None,
        turn: None,
        model: leaving.model,
        mode,
        narrowing,
    }
}

fn still_told(space: &SpaceName, untold: Untold, mode: &ModeName) -> HandoffBrief {
    if untold.mode == *mode {
        return untold.brief;
    }
    let changed = HandoffBrief {
        told: brief::changed_mode(space, &untold.mode, mode),
        note: None,
    };
    brief::after(untold.brief, changed, true)
}

#[cfg(test)]
mod tests;
