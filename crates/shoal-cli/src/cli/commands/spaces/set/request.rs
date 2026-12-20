use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{protocol::AlertTarget, space_names::SpaceSelector, status::StatusAnswer};
use shoal_selectors::Selector;

use crate::cli::{
    args::space::SetArgs,
    context::{CommandContext, Context},
    ui::Acting,
};
use shoal_protocol::references::WrittenIn;

const NAME_REQUEST: &str = "Please name this space after its current work in a few words with `shoal set --name \"<name>\"`.";

pub(super) fn asking() -> Acting {
    Acting::request(|space| {
        let to = AlertTarget::Space { space };
        crate::client::alerts::send(
            to,
            None,
            WrittenIn::PlainText,
            NAME_REQUEST.into(),
            Vec::new(),
            true,
        )
    })
}

pub(super) async fn request_name(
    ctx: &CommandContext<SetArgs>,
    selector: SpaceSelector,
) -> Result<i32> {
    let asked = asked_space(ctx, &selector).await?;
    ensure!(
        asked.running,
        "{} has no running agent to ask. Set its name with shoal set {} --name <NAME>",
        asked.label,
        Selector::from(asked.number)
    );
    let to = AlertTarget::Space {
        space: asked.selector,
    };
    let request = NAME_REQUEST.into();
    let wake = true;
    (crate::client::alerts::send(to, None, WrittenIn::PlainText, request, Vec::new(), wake))
        .send(&ctx.paths)
        .await?;
    ctx.emit("Asked the space's agent to choose its name.", ())?;
    Ok(0)
}

struct AskedSpace {
    selector: SpaceSelector,
    label: String,
    number: SpaceNumber,
    running: bool,
}

/// While its machine is offline, as that machine last reported it.
async fn asked_space(ctx: &Context, selector: &SpaceSelector) -> Result<AskedSpace> {
    let status = crate::client::spaces::status(selector.clone())
        .send(&ctx.paths)
        .await?;
    let space = match status {
        StatusAnswer::Live(status) => status.space,
        StatusAnswer::Reported(reported) => {
            let space = reported.space.space;
            return Ok(AskedSpace {
                selector: SpaceSelector::id(&space.id),
                label: shoal_protocol::space_names::label(space.number, &space.name),
                number: space.number,
                running: space.agent_runs_or_sleeps(),
            });
        }
    };
    let id = SpaceSelector::id(space.id());
    let agents = crate::client::agents::running(&ctx.paths, id.clone()).await?;
    Ok(AskedSpace {
        selector: id,
        label: space.label(),
        number: space.number(),
        running: !agents.is_empty(),
    })
}
