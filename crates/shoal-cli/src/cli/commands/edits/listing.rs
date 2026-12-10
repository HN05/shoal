use crate::cli::args::coordination::{EditsArgs, EditsClaimArgs, EditsUnclaimArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    edits::{Edit, EditNumber},
    protocol::EditFilter,
    space_names::SpaceSelector,
    threads::ThreadNumber,
};

use crate::{
    cli::{
        context::Context,
        output::{Palette, Style},
        ui::{self, Cell, Fallback},
    },
    client::edits,
};

impl LeafCommand for EditsArgs {
    const PATH: &'static [&'static str] = &["edits"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Edit>;
}

impl LeafCommand for EditsClaimArgs {
    const PATH: &'static [&'static str] = &["edits", "claim"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<Edit>;
}

impl LeafCommand for EditsUnclaimArgs {
    const PATH: &'static [&'static str] = &["edits", "unclaim"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<Edit>;
}

pub(in crate::cli::commands) async fn list(
    ctx: &CommandContext<EditsArgs>,
    thread: Option<ThreadNumber>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let space = match thread {
        Some(_) => None,
        None => Some(ui::select_space(ctx, space, Fallback::OwnSpace).await?),
    };
    let filter = EditFilter {
        space,
        thread,
        since: None,
    };
    let edits = edits::list(&ctx.paths, filter).await?;
    ctx.show(edits, |edits| {
        for line in rows(edits, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
        if edits.is_empty() {
            outln!("No edits");
        }
    })?;
    Ok(0)
}

pub(in crate::cli::commands) async fn claim(
    ctx: &CommandContext<EditsClaimArgs>,
    numbers: Vec<EditNumber>,
    thread: Option<ThreadNumber>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let space = own_space(ctx, space, &numbers).await?;
    let claimed = edits::claim(&ctx.paths, space, numbers, thread).await?;
    let message = match thread {
        Some(thread) => format!("Claimed {} for thread {thread}.", labels(&claimed)),
        None => format!("Claimed {}.", labels(&claimed)),
    };
    ctx.emit(&message, claimed)?;
    Ok(0)
}

pub(in crate::cli::commands) async fn unclaim(
    ctx: &CommandContext<EditsUnclaimArgs>,
    numbers: Vec<EditNumber>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let space = own_space(ctx, space, &numbers).await?;
    let unclaimed = edits::unclaim(&ctx.paths, space, numbers).await?;
    ctx.emit(&format!("Unclaimed {}.", labels(&unclaimed)), unclaimed)?;
    Ok(0)
}

/// The space whose edits the bare numbers among `numbers` name: `space`,
/// else the caller's own or the current workspace; none without a bare
/// number.
pub(in crate::cli::commands) async fn own_space(
    ctx: &Context,
    space: Option<SpaceSelector>,
    numbers: &[EditNumber],
) -> Result<Option<SpaceSelector>> {
    let bare = numbers
        .iter()
        .any(|number| matches!(number, EditNumber::Own(_)));
    match (space, bare) {
        (Some(space), _) => Ok(Some(space)),
        (None, true) => Ok(Some(ui::select_space(ctx, None, Fallback::OwnSpace).await?)),
        (None, false) => Ok(None),
    }
}

pub(in crate::cli::commands) fn labels(edits: &[Edit]) -> String {
    let own = one_space(edits);
    let labels: Vec<String> = edits.iter().map(|edit| edit.label(own)).collect();
    match labels.len() {
        1 => format!("edit {}", labels[0]),
        _ => format!("edits {}", labels.join(", ")),
    }
}

pub(in crate::cli::commands) fn rows(edits: &[Edit], palette: Palette) -> Vec<String> {
    let own = one_space(edits);
    let cells: Vec<[Cell; 5]> = (edits.iter())
        .map(|edit| {
            let size = match edit.size {
                Some(bytes) => format!("{bytes} bytes"),
                None => format!("+{} −{}", edit.added, edit.removed),
            };
            let thread = edit
                .thread
                .map(|thread| thread.thread().to_string())
                .unwrap_or_default();
            [
                (edit.label(own), Some(Style::Heading)),
                (edit.author.to_string(), Some(Style::Muted)),
                (edit.place(), None),
                (size, None),
                (thread, Some(Style::Muted)),
            ]
        })
        .collect();
    ui::aligned(cells, palette)
}

/// The number of the space all of `edits` are in, whose edits their
/// bare numbers name; none when they are in several.
fn one_space(edits: &[Edit]) -> Option<SpaceNumber> {
    let first = edits.first()?.space.number;
    edits
        .iter()
        .all(|edit| edit.space.number == first)
        .then_some(first)
        .flatten()
}
