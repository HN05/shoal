use crate::cli::{args::changes::PrReviewersArgs, context::CommandContext};
use anyhow::Result;

use super::item_target;
use crate::{
    cli::{args::changes::ItemSelector, client},
    forge::items::review::reviewers::Reviewer,
};

pub(super) async fn reviewers(
    ctx: &CommandContext<PrReviewersArgs>,
    selector: ItemSelector,
) -> Result<i32> {
    let (target, item) = item_target(ctx, selector, client::reviewers).await?;
    let read = client::reviewers(target, item).send(&ctx.paths);
    let reviewers = ctx.progress("Reading reviewers", read).await?;
    ctx.show(reviewers, |reviewers| render(reviewers))?;
    Ok(0)
}

fn render(reviewers: &[Reviewer]) {
    if reviewers.is_empty() {
        outln!("No reviewers");
        return;
    }
    let width = reviewers
        .iter()
        .map(|reviewer| shoal_text::width(&reviewer.name))
        .max()
        .unwrap_or(0);
    for reviewer in reviewers {
        let team = if reviewer.team { " (team)" } else { "" };
        let line = format!(
            "{}  {}{team}",
            shoal_text::pad(&reviewer.name, width),
            reviewer.display_name
        );
        outln!("{}", line.trim_end());
    }
}
