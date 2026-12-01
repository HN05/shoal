//! Alerting the coordinator of a space, or the user without one, of its
//! agent's stops and exits.
use super::{OverloadEnd, ProtectionExt, StoppedAgent};
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use shoal_daemon_base::alerts::AlertKind;

impl Agents {
    /// Tell the user, or the coordinator, that the agent of `space` exited with
    /// `exit_code` or stopped for `overload`. `complete` says its processes are
    /// proven stopped, and `oom_kills` counts what the kernel's OOM killer
    /// killed in its scope. A chat's agent that exits cleanly tells no one,
    /// since the user saw it end.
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
        let clean = overload.is_none() && complete && exit_code.is_some() && oom_kills == 0;
        if clean && space.kind() == crate::model::SpaceKind::Chat {
            return;
        }
        let message = if let Some(OverloadEnd {
            execution: execution_id,
            reason,
            restore_cancelled,
        }) = overload
        {
            let status = exit_code.map_or_else(
                || "without an exit code".into(),
                |code| format!("with code {code}"),
            );
            let recovery = if crate::execution::recovery::record_path(
                &self.paths,
                &space.id,
                execution_id,
            )
            .is_file()
            {
                format!(
                    "resume with shoal resume {} --execution {execution_id}",
                    space.number
                )
            } else {
                "recovery record unavailable; inspect the workspace and relaunch the agent's saved session".into()
            };
            let reconcile = if complete {
                ""
            } else {
                "; its processes are not proven stopped, so the execution stays unknown until they exit or shoal stop stops them"
            };
            let cancelled = restore_cancelled
                .map(|why| format!("; its automatic restore was cancelled: {why}"))
                .unwrap_or_default();
            format!(
                "{agent} stopped after {reason} ({status}){cancelled}; {recovery}{reconcile}; {} and resource leases retained",
                space.kind()
            )
        } else {
            match exit_code {
                Some(code) if complete => format!("{agent} exited with code {code}"),
                Some(code) => format!(
                    "{agent} exited with code {code}, leaving processes behind; stop them with shoal stop {}",
                    space.number
                ),
                None => format!(
                    "{agent} disconnected without reporting; stop what remains of it with shoal stop {}",
                    space.number
                ),
            }
        };
        let message = match oom_kills {
            0 => message,
            kills => format!(
                "{message}; the kernel's OOM killer killed {kills} of its processes for memory"
            ),
        };
        daemon
            .alerts()
            .notify_space(&space.name, &space.id, AlertKind::AgentExited, message)
            .await;
    }

    pub(super) async fn notify_protection_stop(&self, daemon: &dyn Daemon, agent: &StoppedAgent) {
        let StoppedAgent {
            id,
            name,
            workspace,
            workspace_id,
            protection,
            ..
        } = agent;
        let done = (self
            .done_cancels_restore(daemon, workspace_id, protection)
            .await)
            .unwrap_or_else(|error| {
                log!("completion unavailable to the stop notice: {error:#}");
                false
            });
        let recovery = if !agent.recorded {
            "its stop could not be recorded, so it has no automatic restore".into()
        } else if !agent.recover {
            "automatic recovery unavailable: configure [agents.<name>] resume_command with a session restore command".into()
        } else if protection.follows_overload_recovery()
            && !self.config.current().machine.overload.recovery.enabled
        {
            "automatic recovery disabled by machine.overload.recovery.enabled".into()
        } else if done {
            "no automatic restore, since the workspace is marked done; shoal resume withdraws the completion".into()
        } else {
            format!(
                "automatic session restore waits until {}",
                protection.resumes_when
            )
        };
        let space = self.shown_space(workspace_id).await;
        daemon.alerts().notify_space(
            workspace,
            workspace_id,
            AlertKind::AgentStopped,
            format!("Stopping {name}: {}; {recovery}; after the wrapper exits, resume with shoal resume {space} --execution {id}{}; workspace and resource leases retained", protection.reason, if agent.handoff_saved || !agent.recorded { "" } else { "; recovery handoff could not be saved; run shoal stop if the wrapper exits" }),
        )
        .await;
    }
}
