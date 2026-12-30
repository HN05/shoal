use crate::cli::args::create::ConvertArgs;
use crate::cli::context::CommandContext;
use anyhow::Result;

use crate::{
    cli::{
        context::Context,
        output::{Palette, Style},
        ui::{self, Acting, Fallback},
    },
    config::modes::ModeName,
    protocol::{AgentChange, AgentSwitch},
};
use shoal_protocol::space_names::SpaceSelector;

impl crate::cli::leaf::LeafCommand for ConvertArgs {
    const PATH: &'static [&'static str] = &["convert"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = AgentSwitch;
}

pub(super) async fn convert(
    ctx: &CommandContext<ConvertArgs>,
    space: Option<SpaceSelector>,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Result<i32> {
    let acting = converting(mode.clone(), agent.clone());
    let space = ui::select_space(ctx, space, own_space(ctx, &acting)).await?;
    let switched = (crate::client::conversions::convert(space, mode, agent))
        .send(&ctx.paths)
        .await?;
    let name = Palette::stdout(ctx.json).paint(Style::Heading, &switched.space.name);
    let AgentSwitch { to, mode, .. } = &*switched;
    let when = match switched.after_turn {
        true => "after the current turn",
        false => "now",
    };
    let change = match switched.from.as_ref() == Some(to) {
        true => format!("{to} restarts {name} in the {mode} mode {when}."),
        false => format!(
            "{to} takes over {name} in the {mode} mode {when}. The attached files will contain copies of the previous agent's sessions."
        ),
    };
    let text = format!(
        "{change} shoal view {number} shows how far it is",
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

pub(super) fn converting(mode: Option<ModeName>, agent: AgentChange) -> Acting {
    Acting::request(move |space| {
        crate::client::conversions::convert(space, mode.clone(), agent.clone())
    })
}
