use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, bail};

use crate::{
    client::{
        agents,
        connection::{CommandPaths, Daemon as _},
    },
    installed::Executable,
    protocol::{AgentMethod, WakeEnd},
    workers::{Worker, internal_arguments},
};

struct Origin {
    executable: Executable,
    upgraded: AtomicBool,
}

impl Origin {
    fn at(executable: Executable) -> Self {
        Self {
            executable,
            upgraded: AtomicBool::new(false),
        }
    }
}

pub(crate) async fn send_report(paths: &CommandPaths, report: AgentMethod) -> bool {
    send(paths, report).await.is_ok()
}

pub(crate) async fn send(paths: &CommandPaths, method: AgentMethod) -> Result<()> {
    static ORIGIN: OnceLock<Origin> = OnceLock::new();
    let origin = ORIGIN.get_or_init(|| Origin::at(crate::installed::started().clone()));
    send_from(paths, origin, method).await
}

async fn send_from(paths: &CommandPaths, origin: &Origin, method: AgentMethod) -> Result<()> {
    let json = serde_json::to_string(&method)?;
    if !origin.upgraded.load(Ordering::Relaxed) {
        match send_direct(paths, method).await {
            Err(error) if error.is::<shoal_protocol::connection::ProtocolMismatch>() => {
                origin.upgraded.store(true, Ordering::Relaxed);
            }
            result => return result,
        }
    }
    relay(paths, &origin.executable, &json).await
}

async fn relay(paths: &CommandPaths, executable: &Executable, report: &str) -> Result<()> {
    let installed = executable
        .installed()
        .context("no replacement Shoal for the new daemon protocol")?;
    let worker = Worker::ProxyReport { report };
    let mut relay = tokio::process::Command::new(installed);
    crate::env::hand_down(relay.as_std_mut());
    if let Some(scope) = paths.scope() {
        relay.env(crate::env::SCOPE_TOKEN, scope.expose());
    }
    relay.args(internal_arguments(paths, false, worker));
    shoal_subprocess::Run::new(relay)
        .checked()
        .await
        .context("run the installed Shoal for the agent wrapper")?;
    Ok(())
}

pub async fn send_relayed(paths: &CommandPaths, request: &str) -> Result<i32> {
    send_direct(paths, serde_json::from_str(request)?).await?;
    Ok(0)
}

async fn send_direct(paths: &CommandPaths, method: AgentMethod) -> Result<()> {
    match method {
        AgentMethod::AwaitAgentWake {
            workspace,
            due,
            hooked,
        } => agents::await_wake(paths, workspace, due, hooked).await,
        AgentMethod::ReportWakeEnd {
            space,
            ended: ended @ WakeEnd::Failed { .. },
        } => agents::report_wake_end(paths, space, ended).await,
        AgentMethod::ReportProxyRetry { .. }
        | AgentMethod::ReportSubagentRequest { .. }
        | AgentMethod::ReportUpstreamReset { .. }
        | AgentMethod::ReportUpstreamLimit { .. }
        | AgentMethod::ReportUpstreamAnswered { .. }
        | AgentMethod::ReportJobContainers { .. }
        | AgentMethod::ReportTurnFailure {
            execution: Some(_), ..
        }
        | AgentMethod::ReportInput { .. }
        | AgentMethod::ReportTyping { .. } => agents::report(paths, method).await,
        _ => bail!("the proxy-report worker sends only a wrapper's requests"),
    }
}

#[cfg(test)]
mod tests;
