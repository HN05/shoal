use anyhow::Result;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Query;

use crate::cli::output::Palette;
use crate::cli::{args::PageArgs, args::space::StatusArgs, context::CommandContext};

/// One line per entity on the page `page` of what `query` names, where an
/// item without its owner takes the one of the space `context`.
pub(super) async fn show(
    ctx: &CommandContext<StatusArgs>,
    query: Query,
    context: Option<SpaceSelector>,
    page: &PageArgs,
) -> Result<()> {
    let lines = crate::client::spaces::status_lines(&ctx.paths, vec![query], context, page.page());
    let lines = lines.await?;
    if !ctx.json {
        for note in &lines.partial {
            eprintln!("warning: {note}");
        }
    }
    ctx.show(lines, |lines| {
        for line in crate::cli::status_lines::render(lines, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })
}
