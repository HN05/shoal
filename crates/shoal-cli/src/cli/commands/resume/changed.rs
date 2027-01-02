use crate::cli::{context::CommandContext, leaf::Prints};
use crate::client::output::starts::Started;
use anyhow::{Context as _, Result};
use shoal_ids::execution_ids::ExecutionId;

use super::reports;
use crate::{
    execution::recovery::{LastSession, LastSessionExt as _, changes::Change},
    model::Space,
    subject::Subject,
};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_workers::launch::SessionOrigin;

/// How the agent of a changed space starts: as `session` saved it, told
/// `told`, from a fork of the session `fork` when given, replacing the
/// saved agents and commands of the executions it `restores` once it has
/// started.
struct ChangedStart {
    session: LastSession,
    change: Change,
    fork: Option<AgentSessionId>,
    told: Subject,
    restores: Vec<ExecutionId>,
}

/// From a fork of its session where it may and its agent can, otherwise as a
/// new agent told how the space changed. It takes what it `restores` once
/// it has started.
pub(super) async fn start_changed<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    space: &Space,
    session: LastSession,
    change: Change,
    handoff: Option<&str>,
    restores: Vec<ExecutionId>,
) -> Result<i32> {
    let fork = match &session.session {
        Some(saved) => {
            let forks = shoal_workers::resume::launch::forks;
            let forks = forks(&ctx.paths, space, &change, (&session.agent, saved)).await?;
            forks.then(|| saved.clone())
        }
        None => None,
    };
    let handoff = session.ending().with_prompt(handoff);
    reports::starting_changed(&session.agent, &change, fork.is_some());
    let start = ChangedStart {
        told: change.told(
            space,
            fork.is_some(),
            session.ending().mid_turn(),
            handoff.as_deref(),
        ),
        session,
        change,
        fork,
        restores,
    };
    launch_in(ctx, space, start).await
}

/// A handoff's new tool takes the model and effort asked of it over its
/// configured ones; any other agent takes those it ran with.
async fn launch_in<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    space: &Space,
    start: ChangedStart,
) -> Result<i32> {
    let ChangedStart {
        session,
        change,
        fork,
        told,
        restores,
    } = start;
    let agent = &session.agent;
    let launch: crate::agent::Agent = agent
        .name()
        .parse()
        .with_context(|| format!("cannot start agent {agent} of {}", space.name))?;
    let model = match change {
        Change::HandedOver(_) => shoal_workers::launch::ModelRequest::Override,
        _ => shoal_workers::launch::ModelRequest::Kept,
    };
    let options = shoal_workers::launch::LaunchOptions {
        replaces: restores,
        origin: fork.map_or(SessionOrigin::New, SessionOrigin::Fork),
        model: model(session.model.clone()),
        narrowing: session.narrowing,
    };
    let mode = session.mode.clone();
    let opening = match change {
        Change::HandedOver(brief) | Change::ChangedMode(brief) => {
            shoal_workers::launch::Opening::New {
                mode,
                subject: Some(told),
                note: brief.note,
            }
        }
        Change::Converted => shoal_workers::launch::Opening::New {
            mode,
            subject: Some(told),
            note: None,
        },
        Change::Copied(_) | Change::Moved => shoal_workers::launch::Opening::Told {
            mode,
            message: told.text,
        },
    };
    let records = shoal_workers::homes::records(&ctx.paths, &SpaceSelector::id(&space.id)).await?;
    let caller = ctx.caller();
    shoal_workers::launch::launch_agent(caller, ctx, launch, records, opening, vec![], options)
        .await
}
