use anyhow::{Context as _, Result};

use super::reports;
use crate::cli::{context::CommandContext, leaf::Prints};
use crate::client::output::starts::Started;
use crate::{
    execution::recovery::{LastSession, SavedCommand},
    model::Space,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_workers::launch::{LaunchOptions, ModelRequest, Opening, SessionOrigin};

/// Start the agent its restart gave a new session, as it ran before, told only
/// the task of that restart. The user hears of the stopped `commands` instead.
pub(super) async fn start_fresh<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    space: &Space,
    session: LastSession,
    commands: Vec<SavedCommand>,
) -> Result<i32> {
    reports::starting_fresh(&session.agent);
    if !commands.is_empty() {
        reports::commands_not_told(space, &commands);
    }
    let restores = std::iter::once(session.execution)
        .chain(commands.into_iter().map(|command| command.id))
        .collect();
    let agent: crate::agent::Agent = (session.agent.name().parse())
        .with_context(|| format!("cannot start agent {} of {}", session.agent, space.name))?;
    let opening = Opening::Fresh {
        mode: session.mode,
        prompt: session.restart.and_then(|brief| brief.prompt),
    };
    let options = LaunchOptions {
        replaces: restores,
        origin: SessionOrigin::New,
        model: ModelRequest::Kept(session.model),
        narrowing: session.narrowing,
    };
    let home = shoal_workers::homes::records(&ctx.paths, &SpaceSelector::id(&space.id)).await?;
    shoal_workers::launch::launch_agent(ctx.caller(), ctx, agent, home, opening, vec![], options)
        .await
}
