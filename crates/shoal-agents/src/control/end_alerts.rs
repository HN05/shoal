//! Alerting the coordinator of a space, or the user without one, of its
//! agent's stops and exits, as [`decide`] decides from what this module
//! reads first.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;

pub mod decide;

use super::{OverloadEnd, ProtectionExt as _, StoppedAgent};
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use decide::{End, Exit, Restore, SpaceState, Stop, StopEnd, Stopped};

impl Agents {
    /// Tell the coordinator, or the user, that the agent of `space` exited
    /// with `exit_code` or stopped for `overload`, when [`decide::alert`]
    /// says so. `complete` says its processes are proven stopped, and
    /// `oom_kills` counts what the kernel's OOM killer killed in its scope.
    #[expect(
        clippy::too_many_arguments,
        reason = "what the exit reports, beside the daemon"
    )]
    pub async fn notify_agent_exit(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        agent: &crate::agent::Agent,
        exit_code: Option<i32>,
        complete: bool,
        overload: Option<OverloadEnd<'_>>,
        oom_kills: u64,
    ) {
        let stop = match overload {
            Some(end) => Some(self.stop_end(end).await),
            None => None,
        };
        let exit = Exit {
            agent,
            space: space.number,
            worktree: space.worktree().is_some(),
            exit_code,
            complete,
            oom_kills,
            stop,
        };
        let state = self.ended_in(daemon, &space.id, false).await;
        self.send_end_alert(daemon, &space.name, &space.id, &End::Exit(exit), state)
            .await;
    }

    /// Tell the coordinator, or the user, that protection stopped `agent`,
    /// when [`decide::alert`] says so.
    pub(super) async fn notify_protection_stop(&self, daemon: &dyn Daemon, agent: &StoppedAgent) {
        let stopped = Stopped::of(&agent.protection.cause, agent.between_turns);
        let space = self.shown_space(&agent.workspace_id).await;
        let stop = Stop {
            agent: &agent.name,
            execution: &agent.id,
            space: &space,
            protection: &agent.protection,
            stopped,
            restore: self.restore_of(agent),
            handoff_saved: agent.handoff_saved,
        };
        let waits_matter = stopped == Stopped::BetweenTurns;
        let state = self
            .ended_in(daemon, &agent.workspace_id, waits_matter)
            .await;
        let (name, id) = (&agent.workspace, &agent.workspace_id);
        self.send_end_alert(daemon, name, id, &End::Stop(stop), state)
            .await;
    }

    /// The protection stop `end` that an execution ended after, with
    /// whether its agent is saved as stopped.
    async fn stop_end<'a>(&self, end: OverloadEnd<'a>) -> StopEnd<'a> {
        let saved = self.saved_of(end.execution).await;
        let kind = saved.ok().flatten().map(|(_, entry)| entry.kind());
        StopEnd {
            execution: end.execution,
            cause: end.cause,
            restore_cancelled: end.restore_cancelled,
            recovery_record: kind == Some(crate::execution::recovery::SavedKind::Stopped),
        }
    }

    /// How the stopped `agent` comes back, under the config in effect.
    fn restore_of(&self, agent: &StoppedAgent) -> Restore {
        let recovery = self.config.current().machine.overload.recovery.enabled;
        if !agent.recorded {
            Restore::Unrecorded
        } else if !agent.recover {
            Restore::NoResumeCommand
        } else if agent.protection.follows_overload_recovery() && !recovery {
            Restore::RecoveryDisabled
        } else {
            Restore::Automatic
        }
    }

    /// What the space `id` records as its agent stops or exits, reading
    /// what it waits on only where `waits_matter`. What cannot be read
    /// counts as neither done nor waiting, so the alert goes.
    async fn ended_in(&self, daemon: &dyn Daemon, id: &SpaceId, waits_matter: bool) -> SpaceState {
        let done = (daemon.completions().completion(id).await)
            .map(|completion| completion.is_some())
            .unwrap_or_else(|error| {
                log!("completion of {id} unavailable to its agent's end alert: {error:#}");
                false
            });
        let waits = !done
            && waits_matter
            && (self.space_waits(daemon, id).await).unwrap_or_else(|error| {
                log!("what {id} waits on unavailable to its agent's end alert: {error:#}");
                false
            });
        SpaceState { done, waits }
    }

    /// Send the alert `end` makes in a space in `state` about the space `id`,
    /// named `name`, if [`decide::alert`] makes one.
    async fn send_end_alert(
        &self,
        daemon: &dyn Daemon,
        name: &SpaceName,
        id: &SpaceId,
        end: &End<'_>,
        state: SpaceState,
    ) {
        if let Some(alert) = decide::alert(end, state) {
            (daemon.alerts())
                .notify_space(name, id, alert.kind, alert.message)
                .await;
        }
    }
}
