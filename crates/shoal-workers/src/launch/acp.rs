//! Launches of agents that speak the Agent Client Protocol: detached from any
//! terminal, with the execution wrapper as their client.
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

use anyhow::Result;
use shoal_core::execution::{self, DetachedLaunch};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::protocol::{DetachedRun, Launched};

use super::Launch;
use crate::{
    agent::Agent,
    agents::{AgentHome, ensure_available},
    caller::Caller,
    client::output::starts::Started,
    config::Effective,
    execution::acp::Opening,
    launch::SessionOrigin,
    model::Space,
    report::Report,
};

/// Start `launch` detached and tracked like any other command of its space,
/// with the wrapper as the agent's client, which starts its session with
/// its instructions and first message. The CLI returns once the launch is
/// recorded; the agent's own output goes to a log under Shoal's state.
pub(super) async fn start(
    caller: Caller<'_>,
    report: &impl Report<Started>,
    launch: Launch,
) -> Result<i32> {
    let Launch {
        name,
        space,
        settings,
        instructions,
        prompt,
        args,
        model,
        mode,
        narrowing,
        new_session,
        replaces,
        origin,
        ..
    } = launch;
    let launcher = crate::terminal::launcher_program(&settings, caller.env);
    ensure_available(&name, &settings, launcher)?;
    if let SessionOrigin::Fork(session) = &origin {
        ensure_advertises_fork(caller.paths, &name, session)?;
    }
    let home = space.home()?;
    let command = command(caller, home, &settings, &name, args).await?;
    let files = super::detached::session_files(caller.paths, home.id(), &name);
    let opening = Opening {
        sessions: caller.paths.acp_sessions(home.id()),
        directories: crate::homes::dirs(caller.paths, home, &settings, &name).await,
        mcp_servers: crate::agents::acp::mcp_servers(&settings, crate::env::inherited_path()),
        instructions,
        prompt,
        origin,
        model: model.clone(),
    };
    let opening_file = files.with_extension("opening.json");
    opening.write(&opening_file)?;
    let agent = shoal_protocol::executions::TrackedAgent {
        name,
        model,
        mode,
        narrowing,
        new_session,
    };
    let wrapper = execution::Wrapper {
        queue_entry: caller.launch.queue_entry.as_ref(),
        restores: &replaces,
        acp: Some(&opening_file),
        ..Default::default()
    };
    let log = files.with_extension(crate::paths::SESSION_LOG);
    let space = super::detached::execution_space(home);
    let launched =
        execution::launch_detached(caller.paths, &space, log, command, &wrapper, Some(&agent))
            .await
            .inspect_err(|_| discard(&opening_file))?;
    report_session(report, home, &agent.name, &launched.detach())?;
    Ok(0)
}

/// Refuse to fork `session` of agent `name` when the agent that ran it did
/// not advertise forking, as its session file records. Without a record,
/// the wrapper finds out.
fn ensure_advertises_fork(
    paths: &crate::paths::Paths,
    name: &Agent,
    session: &AgentSessionId,
) -> Result<()> {
    let advertised = crate::execution::acp::recorded_advertisement(paths, session);
    anyhow::ensure!(
        advertised.is_none_or(|advertised| advertised.fork),
        "cannot fork a session of {name}: it does not advertise forking sessions over ACP"
    );
    Ok(())
}

/// The command that starts agent `name` at `home` with the extra `args`,
/// which takes no prompt or model: the wrapper sends those.
async fn command(
    caller: Caller<'_>,
    home: AgentHome<'_>,
    settings: &Effective,
    name: &Agent,
    args: Vec<OsString>,
) -> Result<Vec<OsString>> {
    let no_prompt = OsStr::new("");
    crate::homes::expand(
        caller.paths,
        home,
        &settings.launchers,
        name.name(),
        args,
        &[("{prompt}", no_prompt)],
    )
    .await
}

/// Remove the opening of a session that never started.
fn discard(opening: &Path) {
    if let Err(error) = std::fs::remove_file(opening)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("warning: cannot remove {}: {error}", opening.display());
    }
}

/// Report the session of agent `name` that `launch` started at `home`.
fn report_session(
    report: &impl Report<Started>,
    home: AgentHome<'_>,
    name: &Agent,
    launch: &DetachedLaunch,
) -> Result<()> {
    let space: Space = match home {
        AgentHome::Workspace(workspace) => workspace.clone().into(),
        AgentHome::Chat { chat, .. } => chat.clone(),
    };
    let message = format!(
        "Started {name} over ACP in {} (execution {}, pid {})\nOutput: {}",
        space.name,
        launch.execution_id,
        launch.pid,
        launch.log.display(),
    );
    let launched = Launched {
        space: Box::new(space),
        entry: None,
        warnings: Vec::new(),
        start: shoal_protocol::protocol::Started::Detached(DetachedRun {
            execution_id: launch.execution_id.clone(),
            pid: launch.pid,
            log: launch.log.clone(),
            delivery: Default::default(),
        }),
        machine: None,
        placement: None,
    };
    report.report(&message, launched.into())
}
