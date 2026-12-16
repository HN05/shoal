//! Starting a restored agent of a space that `shoal resume` chose and
//! claimed, in its terminal host's place or in this process.
use anyhow::Result;
use shoal_core::execution::recovery::{Recovery, changes::Change};
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::space_names::SpaceSelector;

use crate::{agent::Agent, hosting, model::Space, protocol::ConfigTarget};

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
