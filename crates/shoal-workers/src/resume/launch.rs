//! Starting a restored agent of a space that `shoal resume` chose and
//! claimed, in its terminal host's place or in this process.
use anyhow::{Context as _, Result};
use shoal_core::execution::recovery::{
    LastSession, LastSessionExt as _, Recovery, changes::Change, resumed_prompt,
};
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    agent::Agent,
    hosting,
    launch::{LaunchOptions, ModelRequest, Opening, SessionOrigin, launch_agent},
    model::Space,
    protocol::ConfigTarget,
    starts::first_issue_subject,
    subject::Subject,
};

/// Run the restore `recovery` resolved of an agent of `space`, which takes
/// the saved agents and commands of the executions it `restores`: where the
/// host for this terminal runs agents in places of its own, there, and
/// otherwise in this process. `source` says what made a restore the user
/// runs here.
pub async fn run_restore(
    caller: crate::caller::Caller<'_>,
    space: &Space,
    recovery: Recovery,
    (restores, source): (Vec<ExecutionId>, Option<LaunchSource>),
) -> Result<i32> {
    let agent = recovery.tracked();
    let selector = SpaceSelector::id(&space.id);
    let settings = crate::settings::of(caller.paths, ConfigTarget::Space(selector.clone())).await?;
    let placed = hosting::AgentSpace::of(space);
    let command = &recovery.command;
    let restore = (restores.as_slice(), source.is_some());
    let ran = hosting::run_agent(caller, &settings, &placed, &agent, restore, command);
    if let Some(code) = ran.await? {
        return Ok(code);
    }
    hosting::label_current(caller, placed.owner()).await?;
    let restoring = (restores, source);
    crate::execution::run_recovery(caller, selector, recovery.command, agent, restoring).await
}

/// Whether `agent` of `space`, which changed as `change` says since its
/// `session` stopped, starts from a fork of that session: where the change
/// allows one and the agent can start from one, as the daemon answers from
/// the space's settings. An agent whose session file records what it
/// advertised forks only where it advertised forking.
pub async fn forks(
    paths: &crate::client::connection::CommandPaths,
    space: &Space,
    change: &Change,
    (agent, session): (&Agent, &AgentSessionId),
) -> Result<bool> {
    if !change.forks() {
        return Ok(false);
    }
    let space = SpaceSelector::id(&space.id);
    let abilities = crate::client::config::agent_abilities(paths, space, agent.clone()).await?;
    let advertised = || crate::execution::acp::recorded_advertisement(paths, session);
    Ok(abilities.forks && advertised().is_none_or(|advertised| advertised.fork))
}

/// How the launch that resumes `session` opens, with `handoff`: from the
/// session it saved, or without one anew on `subject`, told `handoff` after
/// its mode's instructions.
fn resumed_opening(
    session: &LastSession,
    handoff: Option<&str>,
    subject: Option<Subject>,
) -> (Opening, SessionOrigin) {
    let mode = session.mode.clone();
    match &session.session {
        Some(saved) => {
            let message = resumed_prompt(session.ending(), handoff);
            let resumed = Opening::Resumed { mode, message };
            (resumed, SessionOrigin::Resume(saved.clone()))
        }
        None => {
            let note = handoff.map(str::to_owned);
            let anew = Opening::Anew {
                mode,
                subject,
                note,
            };
            (anew, SessionOrigin::New)
        }
    }
}

/// Resume the saved `session` of `space` through a launch, where its
/// agent's launch resumes sessions, with the model and permissions it ran
/// with. It is told why it stopped mid-turn, and `handoff`. It takes the
/// saved agents and commands of the executions it `restores` once it has
/// started. A session that saved no ID starts anew, told `handoff` too. Returns none for an
/// agent that a restore command resumes.
pub async fn resume_through_launch(
    caller: crate::caller::Caller<'_>,
    report: &impl crate::report::Report<crate::client::output::starts::Started>,
    space: &Space,
    (session, handoff, restores): (&LastSession, Option<&str>, Vec<ExecutionId>),
) -> Result<Option<i32>> {
    let paths = caller.paths;
    let selector = SpaceSelector::id(&space.id);
    let settings = crate::settings::of(paths, ConfigTarget::Space(selector.clone())).await?;
    let integration = crate::agents::agent_integration(&settings, &session.agent);
    if !integration.launch().resumes_sessions() {
        return Ok(None);
    }
    let subject = match session.session {
        Some(_) => None,
        None => first_issue_subject(paths, selector.clone(), &space.links).await?,
    };
    let (opening, origin) = resumed_opening(session, handoff, subject);
    let options = LaunchOptions {
        replaces: restores,
        origin,
        model: ModelRequest::Kept(session.model.clone()),
        narrowing: session.narrowing,
    };
    let agent: Agent = (session.agent.name().parse())
        .with_context(|| format!("cannot resume agent {} of {}", session.agent, space.name))?;
    let home = crate::homes::records(paths, &selector).await?;
    launch_agent(caller, report, agent, home, opening, vec![], options)
        .await
        .map(Some)
}

#[cfg(test)]
mod tests;
