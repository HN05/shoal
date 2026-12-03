//! Starting the agent of a space whose saved session is gone, which its tool
//! cannot resume, in a new session as its first launch started one.
use crate::cli::{context::CommandContext, leaf::Prints};
use crate::client::output::starts::Started;
use anyhow::{Context as _, Result};
use shoal_ids::execution_ids::ExecutionId;

use super::reports;
use crate::{
    execution::recovery::{LastSession, SavedCommand},
    model::{Space, SpaceLinks},
    subject::Subject,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_workers::launch::{LaunchOptions, ModelRequest, Opening};

/// Start the agent `session` saved in `space` in a new session, in its mode,
/// on the issue the space works, with the model and permissions it ran
/// with. The new session is told nothing of the stopped `commands`, which
/// the user hears of instead. It takes the saved agents of the executions
/// it `restores`, and the commands, once it has started.
pub(super) async fn start_anew<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    space: &Space,
    session: LastSession,
    mut restores: Vec<ExecutionId>,
    commands: Vec<SavedCommand>,
) -> Result<i32> {
    reports::starting_anew(&session.agent);
    if !commands.is_empty() {
        reports::commands_not_told(space, &commands);
    }
    restores.extend(commands.into_iter().map(|command| command.id));
    let agent: crate::agent::Agent = (session.agent.name().parse())
        .with_context(|| format!("cannot start agent {} of {}", session.agent, space.name))?;
    let selector = SpaceSelector::id(&space.id);
    let opening = Opening::Anew {
        mode: session.mode,
        subject: subject(ctx, &selector, &space.links).await?,
    };
    let options = LaunchOptions {
        replaces: restores,
        fork: None,
        model: ModelRequest::Kept(session.model),
        narrowing: session.narrowing,
    };
    let home = shoal_workers::homes::records(&ctx.paths, &selector).await?;
    shoal_workers::launch::launch_agent(ctx.caller(), ctx, agent, home, opening, vec![], options)
        .await
}

/// What a new session of the agent of the space `space` with `links` starts
/// on: the first issue it was assigned, which a launch on it starts on too.
async fn subject<C>(
    ctx: &CommandContext<C>,
    space: &SpaceSelector,
    links: &SpaceLinks,
) -> Result<Option<Subject>> {
    let Some(issue) = links.issues.first() else {
        return Ok(None);
    };
    let subject = shoal_workers::starts::issue_subject(&ctx.paths, space.clone(), &issue.url);
    subject.await.map(Some)
}
