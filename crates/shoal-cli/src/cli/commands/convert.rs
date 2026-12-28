use crate::cli::args::create::ConvertAgentArgs;
use crate::cli::context::CommandContext;
use anyhow::Result;

use crate::{
    cli::{
        context::Context,
        output::{Palette, Style},
        ui::{self, Acting, Fallback},
    },
    config::modes::ModeName,
    protocol::AgentChange,
};
use shoal_protocol::space_names::SpaceSelector;

impl crate::cli::leaf::LeafCommand for ConvertAgentArgs {
    const PATH: &'static [&'static str] = &["convert", "agent"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = shoal_protocol::protocol::AgentSwitch;
}

pub(super) async fn to_agent(
    ctx: &CommandContext<ConvertAgentArgs>,
    space: Option<SpaceSelector>,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Result<i32> {
    let switching = to_agent_request(mode.clone(), agent.clone());
    let space = ui::select_space(ctx, space, own_space(ctx, &switching)).await?;
    let switched = (crate::client::conversions::to_agent(space, mode, agent))
        .send(&ctx.paths)
        .await?;
    let name = Palette::stdout(ctx.json).paint(Style::Heading, &switched.space.name);
    let to = &switched.to;
    let when = match switched.after_turn {
        true => "after the current turn",
        false => "now",
    };
    let text = format!(
        "{to} takes over {name} {when}. The attached files will contain copies of the previous agent's sessions. shoal view {number} shows how far it is",
        number = shoal_selectors::Selector::from(switched.space.number)
    );
    ctx.emit(&text, *switched)?;
    Ok(0)
}

/// Where a conversion's space comes from without `--space`: an agent's own
/// space, or the user's current workspace, else a picker.
fn own_space<'a>(ctx: &Context, acting: &'a Acting) -> Fallback<'a> {
    match ctx.paths.is_scoped() {
        true => Fallback::OwnSpace,
        false => Fallback::Picker(acting),
    }
}

pub(super) fn to_agent_request(mode: Option<ModeName>, agent: AgentChange) -> Acting {
    Acting::request(move |space| {
        crate::client::conversions::to_agent(space, mode.clone(), agent.clone())
    })
}
