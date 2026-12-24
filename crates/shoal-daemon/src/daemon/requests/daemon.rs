//! The daemon's answers to [`DaemonMethod`] and exit requests, and who may
//! send them.
use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_daemon_base::permitted_actions::Action;
use shoal_protocol::scope_tokens::ScopeToken;
use tokio::net::UnixStream;

use super::super::{
    Manager, Server,
    answer::{self, Answer, OperationGuard},
    daemon_exit::Ending,
    exit_wait::{self, Quiet},
    scope::{self, Caller, Scoped},
    shutdown_stop::StoppedSpaces,
    target_checks::{Checked, TargetCheck},
};
use crate::{
    config::permissions::PermissionKey,
    protocol::{
        self, Body, DaemonMethod, DaemonStatus, Exit, ExitRequest, ExitWhen, Exited, Response,
    },
};
use shoal_protocol::space_names::SpaceSelector;

mod config;

/// The daemon's own requests, which read how it runs.
pub(super) async fn handle(
    server: &Server,
    method: DaemonMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        DaemonMethod::Status => Body::Status(status(server).await?),
        DaemonMethod::ReloadConfig => Body::ConfigReloaded(config::reload(&server.manager).await?),
        DaemonMethod::SlowUnits { since, machine } => Body::SlowUnits(
            server
                .manager
                .slow_units(caller, since, machine.as_deref())
                .await?,
        ),
        DaemonMethod::ChangeLog(query) => {
            Body::ChangeLogEntries(server.manager.change_log(query).await?)
        }
        DaemonMethod::CopyStore { destination } => {
            server.manager.copy_store(destination).await?;
            Body::Ok
        }
        DaemonMethod::ChangeLogRecords => Body::ChangeLogRecords(server.manager.live_records()?),
    }))
}

impl Checked for DaemonMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::Status
            | Self::ReloadConfig
            | Self::SlowUnits { .. }
            | Self::ChangeLog(_)
            | Self::ChangeLogRecords
            | Self::CopyStore { .. } => None,
        }
    }
}

impl Scoped for DaemonMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        // Reloading applies the config on disk and stops nothing, so a
        // setup agent may apply the config it wrote. The slow record reads
        // as far as the caller's scope reaches.
        if let Some(reading) = store_reading(self) {
            let action = Action::new(PermissionKey::ReadStore, reading);
            manager
                .coordination
                .authorize_action(manager, caller, action)
                .await?;
        }
        Ok(None)
    }

    fn need(&self) -> Need {
        match self {
            DaemonMethod::ReloadConfig | DaemonMethod::CopyStore { .. } => Need::Control,
            DaemonMethod::Status
            | DaemonMethod::SlowUnits { .. }
            | DaemonMethod::ChangeLog(_)
            | DaemonMethod::ChangeLogRecords => Need::ReadControlled(Reading::Only),
        }
    }
}

/// Stopping or restarting the daemon is the `daemon` permission's.
impl Scoped for ExitRequest {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        let action = Action::new(PermissionKey::Daemon, exit_command(self));
        manager
            .coordination
            .authorize_action(manager, caller, action)
            .await?;
        Ok(None)
    }

    fn need(&self) -> Need {
        Need::Control
    }
}

/// The command that reads the store through `method`, which the
/// `read_store` permission governs, as an approval of it names it.
fn store_reading(method: &DaemonMethod) -> Option<String> {
    match method {
        DaemonMethod::Status | DaemonMethod::ReloadConfig | DaemonMethod::SlowUnits { .. } => None,
        DaemonMethod::ChangeLog(_) => Some("shoal daemon dump".to_owned()),
        DaemonMethod::ChangeLogRecords => Some("shoal daemon dump --records".to_owned()),
        DaemonMethod::CopyStore { destination } => Some(format!(
            "shoal daemon dump --database {}",
            destination.display()
        )),
    }
}

/// The command that sends `request`, which an approval of it names.
fn exit_command(request: &ExitRequest) -> String {
    let exit = match request.exit {
        Exit::Stop => "stop",
        Exit::Restart => "restart",
    };
    let when = match request.when {
        ExitWhen::Now => " --force",
        ExitWhen::Idle => "",
        ExitWhen::IfIdle => " --no-wait",
    };
    format!("shoal daemon {exit}{when}")
}

/// How the daemon runs.
async fn status(server: &Server) -> Result<DaemonStatus> {
    let disk = server.manager.disk_status.borrow().clone();
    Ok(DaemonStatus {
        pid: std::process::id(),
        version: env!("CARGO_PKG_VERSION").into(),
        uptime_secs: server.started.elapsed().as_secs(),
        managed: server.managed,
        unread_notifications: server.manager.notifications.unread().await?,
        access_stalls: server.manager.file_access.stalls(),
        disk,
        cleanup_error: server.manager.spaces.cleanup_problem(),
        hub: server.manager.hub.hub_role(&*server.manager).await?,
        paused: server.manager.agents.paused_since(),
        keep_awake: server.manager.agents.keep_awake_state(),
        work_memory: crate::daemon::work_memory::limit_status(
            &server.manager.config(),
            &server.manager.host,
        ),
    })
}

/// Reply to an exit request the caller's scope allows, then end the daemon
/// with what the request asks of running work, which answers again once that
/// work has ended. An exit that waits first holds back new work until
/// nothing it would cut off runs, telling the client what runs meanwhile,
/// and ends nothing once the client hangs up or `when` refuses to wait. The
/// daemon ends even when the client hung up after its reply.
pub(in crate::daemon) async fn exit(
    mut stream: UnixStream,
    request_id: u64,
    server: &Server,
    scope: Option<&ScopeToken>,
    mut request: ExitRequest,
    guard: OperationGuard,
) -> Result<()> {
    if let Err(error) = scope::authorize(&server.manager, scope, &mut request).await {
        let body = answer::refusal(&error);
        // The reply is written under the operation, as every reply is.
        return protocol::write(&mut stream, &Response::new(request_id, body)).await;
    }
    let (quiet, _operation) = match request.when {
        ExitWhen::Now => (None, Some(guard)),
        when @ (ExitWhen::Idle | ExitWhen::IfIdle) => {
            // The exit's own request would keep the daemon from quiescing.
            drop(guard);
            let waiting =
                exit_wait::wait(&server.manager, &mut stream, request_id, request.exit, when);
            match waiting.await? {
                Some(quiet) => (Some(quiet), None),
                None => return Ok(()),
            }
        }
    };
    let replied = protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await;
    let requested = RequestedExit {
        ending: request.exit.into(),
        stream,
        request_id,
        quiet,
    };
    // A full channel already holds an earlier request, which wins.
    let _ = server.exit.try_send(requested);
    replied
}

/// What an exit that `stopped` spaces left for `shoal resume`: those of
/// them whose work waits for it, when it stopped every running space's work
/// there, else stopped work in spaces it cannot name.
async fn exited(manager: &Manager, stopped: &StoppedSpaces) -> Exited {
    if !stopped.every {
        let spaces = Vec::new();
        return Exited {
            stopped_work: true,
            spaces,
        };
    }
    let spaces: Vec<_> = (manager
        .agents
        .awaiting_restore(&stopped.spaces)
        .await
        .into_iter())
    .map(|space| space.number)
    .collect();
    Exited {
        stopped_work: !spaces.is_empty(),
        spaces,
    }
}

/// An exit a client asked for, with the connection that hears what the
/// daemon left once its work has ended, and for an exit that waited, the
/// work it holds off until the daemon has exited.
pub(in crate::daemon) struct RequestedExit {
    pub ending: Ending,
    stream: UnixStream,
    request_id: u64,
    quiet: Option<Quiet>,
}

impl RequestedExit {
    /// Let the work a stop ends take operations, which the exit's wait held
    /// off, once the daemon accepts no more requests: stopped executions
    /// record their ends under one. A restart keeps them held off, so an
    /// execution that changes meanwhile detaches for the next daemon, as for
    /// an update.
    pub fn ending_work(&mut self) {
        if let (Ending::Stop, Some(quiet)) = (self.ending, &mut self.quiet) {
            quiet.release_operations();
        }
    }

    /// Tell the client what ending work that `stopped` spaces left for
    /// `shoal resume`, after the reply to its request, which every release
    /// reads alone.
    pub async fn answer(&mut self, manager: &Manager, stopped: &StoppedSpaces) {
        let exited = exited(manager, stopped).await;
        let response = Response::new(self.request_id, Body::Exited(exited));
        // The client may have hung up.
        let _ = protocol::write(&mut self.stream, &response).await;
    }
}

#[cfg(test)]
mod tests;
