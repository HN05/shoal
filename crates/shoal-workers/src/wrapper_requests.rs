use anyhow::Result;

use crate::client::connection::CommandPaths;

/// The binary an agent's wrapper started from, and whether an upgraded
/// daemon refused its protocol. After that, its reports go to the installed
/// release at once, rather than to a call bound to fail.
struct Origin {
    executable: crate::installed::Executable,
    upgraded: std::sync::atomic::AtomicBool,
}

impl Origin {
    fn at(executable: crate::installed::Executable) -> Self {
        Self {
            executable,
            upgraded: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// Send a wrapper's `report` to the daemon, through the installed release
/// when an upgrade changed the daemon's protocol under this wrapper;
/// whether the daemon took it.
pub(crate) async fn send_report(
    paths: &CommandPaths,
    report: crate::protocol::AgentMethod,
) -> bool {
    send_from(paths, origin(), report).await
}

/// [`send_report`] from the wrapper `origin` describes.
async fn send_from(
    paths: &CommandPaths,
    origin: &Origin,
    report: crate::protocol::AgentMethod,
) -> bool {
    use std::sync::atomic::Ordering;
    let Ok(json) = serde_json::to_string(&report) else {
        return false;
    };
    if !origin.upgraded.load(Ordering::Relaxed) {
        match crate::client::agents::report(paths, report).await {
            Ok(()) => return true,
            Err(error) if error.is::<shoal_protocol::connection::ProtocolMismatch>() => {
                origin.upgraded.store(true, Ordering::Relaxed);
            }
            Err(_) => return false,
        }
    }
    relay(paths, &origin.executable, &json).await
}

/// The wrapper's own [`Origin`], the binary it started from.
fn origin() -> &'static Origin {
    static ORIGIN: std::sync::OnceLock<Origin> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(|| Origin::at(crate::installed::started().clone()))
}

/// Hand `report`, a proxy report's JSON, to the binary installed over
/// `executable`, whose protocol the upgraded daemon speaks; whether it sent
/// it. Nothing runs when nothing replaced it.
async fn relay(
    paths: &CommandPaths,
    executable: &crate::installed::Executable,
    report: &str,
) -> bool {
    let Some(installed) = executable.installed() else {
        return false;
    };
    let worker = crate::workers::Worker::ProxyReport { report };
    let Ok(argv) = crate::workers::internal_command(paths, true, worker) else {
        return false;
    };
    let mut relay = tokio::process::Command::new(installed);
    crate::env::hand_down(relay.as_std_mut());
    relay
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// Send `report`, the JSON of a report a wrapper of an older release could
/// not, as the `proxy-report` worker does. Only the wrapper's own reports,
/// its proxy's and the keys its agent reads and Shoal types, go through it.
pub async fn send_relayed(paths: &CommandPaths, report: &str) -> Result<i32> {
    use crate::protocol::AgentMethod;
    let report: AgentMethod = serde_json::from_str(report).map_err(anyhow::Error::from)?;
    anyhow::ensure!(
        matches!(
            report,
            AgentMethod::ReportProxyRetry { .. }
                | AgentMethod::ReportSubagentRequest { .. }
                | AgentMethod::ReportUpstreamReset { .. }
                | AgentMethod::ReportUpstreamLimit { .. }
                | AgentMethod::ReportUpstreamAnswered { .. }
                | AgentMethod::ReportTurnFailure {
                    execution: Some(_),
                    ..
                }
                | AgentMethod::ReportInput { .. }
                | AgentMethod::ReportTyping { .. }
        ),
        "the proxy-report worker sends only a wrapper's reports"
    );
    crate::client::agents::report(paths, report).await?;
    Ok(0)
}

#[cfg(test)]
mod tests;
