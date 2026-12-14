use anyhow::Result;
use shoal_protocol::{
    model::{Space, SpacePlaces, Updated},
    protocol::ConfigTarget,
    space_names::{SpaceName, SpaceSelector},
};
use shoal_workers::hosting;

use crate::{cli::context::Context, sessions::Origin};

pub(super) async fn refresh(ctx: &Context, updated: &Updated) {
    if let Updated::Space(updated) = updated
        && let Some(previous) = &updated.previous_name
        && let Err(error) = relabel(ctx, &updated.space, previous).await
    {
        eprintln!(
            "warning: cannot relabel the places of {}: {error:#}",
            updated.space.label()
        );
    }
}

async fn relabel(ctx: &Context, space: &Space, previous_name: &SpaceName) -> Result<()> {
    let places = crate::client::places::places(&ctx.paths, SpaceSelector::id(&space.id)).await?;
    let shown = shown_places(places);
    let settings = shoal_workers::settings::of(&ctx.paths, ConfigTarget::space(space)).await?;
    let labels = hosting::Renamed::new(&ctx.paths, space, previous_name);
    hosting::relabel_space(&settings, &shown, async |host| labels.labels(host).await).await;
    Ok(())
}

fn shown_places(places: SpacePlaces) -> Vec<Origin> {
    let agents = (places.executions.into_iter()).filter(|execution| execution.agent.is_some());
    let running = agents.filter_map(|execution| execution.origin);
    let mut shown = Vec::new();
    for place in running.chain(places.places) {
        if !shown.contains(&place) {
            shown.push(place);
        }
    }
    shown
}
