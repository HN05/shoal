use std::collections::BTreeMap;

use anyhow::Result;
use shoal_core::ai::SkillDirectory;

use super::Steps;
use crate::control::AdmittedRestore;
use crate::execution_connection::pause::{self, RecordedPause};
use crate::execution_connection::{register_again, start};
use crate::execution_recovery::{self, Resumes};
use crate::executions::decide::{self, Event, Hold, StartedChild, Step};
use crate::places::ExecutionPlace;
use crate::protocol::Control;
use crate::saved_agents::pauses::Halt;
use crate::saved_agents::saving::PausedAgent;

impl Steps<'_, '_> {
    /// Run `step`, returning the result it reports.
    pub(super) async fn run(&mut self, step: Step) -> Result<Option<Event>> {
        let (agents, daemon, restore) = (self.agents, self.daemon, self.restore);
        let id = restore.execution_id;
        Ok(match step {
            Step::Send(control) => {
                self.controls.send(&control).await?;
                None
            }
            Step::Tell(control) => {
                // A lost connection ends the wait through the wrapper's
                // events.
                let _ = self.controls.send(&control).await;
                None
            }
            Step::Resume(resumed) => {
                self.resume(resumed).await?;
                None
            }
            Step::ReportStatus => {
                self.wants_reports.send_replace(true);
                None
            }
            Step::ReportTokens(tokens) => {
                let execution = &mut *self.execution;
                let grants = &mut execution.job_grants;
                super::super::job_tokens::report(self.agents, &execution.space.id, grants, tokens);
                None
            }
            Step::Hold(change) => {
                self.change_hold(change).await;
                None
            }
            Step::AcknowledgeStart {
                child,
                resumed_here,
                restored_record,
            } => Some(self.acknowledge(child, resumed_here, restored_record).await),
            Step::ReleaseChild => {
                let released = agents.release_exited_child(daemon, id, restore.workspace_id);
                Some(Event::ChildReleased(released.await.map_err(text)))
            }
            Step::RegisterAgain { origin } => Some(self.register_again(origin).await),
            Step::KeepCommand { argv, report } => Some(self.keep_command(argv, report).await),
            Step::LeaveRestoreToQueue { environment } => {
                let left = agents
                    .leave_restore_to_queue(daemon, id, &environment)
                    .await;
                Some(Event::RestoreLeft(left))
            }
            Step::RecordPause {
                memory,
                ended,
                cause,
            } => {
                let pause = RecordedPause {
                    reported: memory,
                    ended,
                    sent: cause,
                };
                self.record_pause(pause).await;
                None
            }
            Step::SaveAgent { halt, environment } => {
                Some(self.save_agent(&halt, environment).await)
            }
            Step::StopSurvivors => {
                execution_recovery::stop_survivors(restore).await;
                None
            }
            Step::Prove { patience } => Some(restore.prove(patience).await),
            Step::NotifyRestoreWaits { issue } => {
                restore.notify_waits(&issue).await;
                None
            }
            Step::RestartWaits { issue } => {
                agents.restart_waits(daemon, id, &issue).await;
                None
            }
            Step::Checkpoint => {
                restore.checkpoint().await;
                None
            }
            Step::DoneCancels { protection } => Some(restore.done_cancels(&protection).await),
            Step::QueueRestore => Some(restore.queue().await),
            Step::Settle => Some(restore.settle().await),
            Step::ResumeRestarted { change } => Some(self.resumes().restarted(change).await),
            Step::ResumeAdmitted { grant, protection } => {
                let admitted = AdmittedRestore { grant, protection };
                Some(self.resumes().admitted(admitted).await)
            }
            Step::HandOver { change } => Some(restore.hand_over(change).await),
            Step::FailRestart { reason } => {
                agents.fail_restart(daemon, id, reason).await;
                None
            }
            Step::RecordInteraction => {
                agents.record_agent_interaction(id).await;
                None
            }
            Step::WakeRestore => Some(restore.wake().await),
            Step::Log(message) => {
                crate::log!("{message}");
                None
            }
        })
    }

    /// Keep the command `argv` a pause stopped for `shoal resume`.
    async fn keep_command(
        &self,
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    ) -> Event {
        let (space, id) = (self.restore.workspace_id, self.restore.execution_id);
        let kept = self
            .agents
            .save_stopped_command(self.daemon, space, id, (argv, report));
        let kept = kept.await.map_err(|error| {
            crate::log!("stopped command of {id} not kept: {error:#}");
            text(error)
        });
        Event::CommandKept(kept)
    }

    /// Record that the agent stopped as its wrapper's `pause` reports.
    async fn record_pause(&self, paused: RecordedPause) {
        pause::record_pause(self.agents, self.daemon, self.execution, paused).await;
    }

    /// Save the paused agent for what `halt` paused it for.
    async fn save_agent(&self, halt: &Halt, environment: BTreeMap<String, String>) -> Event {
        let Some(tracked) = &self.execution.agent else {
            return Event::AgentSaved(Err("the execution runs no agent to save".into()));
        };
        let paused = PausedAgent {
            space: self.restore.workspace_id,
            execution: self.restore.execution_id,
            agent: tracked,
            halt,
            restores: self.execution.recover,
            environment,
        };
        Event::AgentSaved(
            self.agents
                .save_paused_agent(self.daemon, paused)
                .await
                .map_err(text),
        )
    }

    /// What resumes the waiting agent in this wrapper.
    fn resumes(&self) -> Resumes<'_> {
        Resumes {
            restore: self.restore,
            runs_under: self.execution.agent.as_ref().map(|agent| agent.narrowing),
            takes_narrowing: self.execution.takes_narrowing,
            skills: self.execution.skills.as_ref(),
        }
    }

    /// Resume the waiting agent as `resumed` says, which then runs under
    /// the narrowing it gives.
    async fn resume(&mut self, resumed: decide::Resumed) -> Result<()> {
        let decide::Resumed {
            ports,
            narrowing,
            saved,
        } = resumed;
        if let (Some(tracked), Some(narrowing)) = (self.execution.agent.as_mut(), narrowing) {
            tracked.narrowing = narrowing;
        }
        let executable = crate::installed::started().identity();
        let resume = Control::Resume {
            ports,
            executable,
            narrowing,
            saved,
        };
        self.controls.send(&resume).await
    }

    async fn change_hold(&mut self, change: Hold) {
        let gates = &self.agents.gates;
        match change {
            Hold::Take if self.hold.is_none() => *self.hold = Some(gates.owned_operation().await),
            Hold::TryTake if self.hold.is_none() => *self.hold = gates.try_owned_operation(),
            Hold::Release => *self.hold = None,
            Hold::Take | Hold::TryTake => {}
        }
    }

    /// Record the start of `child` and acknowledge it, with the update hold.
    async fn acknowledge(
        &mut self,
        child: StartedChild,
        resumed_here: bool,
        restored_record: bool,
    ) -> Event {
        let execution = &mut *self.execution;
        let starting = start::Starting {
            execution_id: &execution.id,
            space: &execution.space,
            agent: (execution.agent.as_ref()).map(|tracked| start::StartingAgent {
                tracked,
                resumed_here,
                unqueued: execution.unqueued,
                source: execution.source.take(),
            }),
            restored_record,
            restores_unclaimed: execution.restores_unclaimed,
            update_hold: self.hold.take(),
        };
        let acknowledged =
            start::acknowledge(self.agents, self.daemon, self.controls, starting, child);
        Event::Acknowledged(acknowledged.await.map_err(text))
    }

    /// Plan the wrapper's registration again from `origin`, keeping the
    /// skill directory its agent's tool reads under the new plan.
    async fn register_again(
        &mut self,
        origin: Option<Box<shoal_terminal::sessions::Origin>>,
    ) -> Event {
        let execution = &mut *self.execution;
        let place = origin.map(|origin| ExecutionPlace {
            origin: *origin,
            agent: execution.agent.is_some(),
        });
        let (id, space, tier) = (&execution.id, &execution.space.id, execution.tier);
        let (plan, skills): (_, Option<SkillDirectory>) =
            register_again(self.agents, self.daemon, id, space, tier, place).await;
        execution.skills = skills;
        // Only the installed release, which the daemon runs, registers again.
        if plan.is_ok() {
            self.agents
                .note_wrapper_protocol(&execution.id, crate::protocol::VERSION)
                .await;
        }
        Event::Reregistered(plan)
    }
}

/// The text a decision reads of `error`.
fn text(error: anyhow::Error) -> String {
    format!("{error:#}")
}
