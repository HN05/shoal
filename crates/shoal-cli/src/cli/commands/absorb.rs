use anyhow::{Context as _, Result};

use crate::cli::{
    args::lifecycle::AbsorbArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    output::{Palette, Style},
    ui,
};
use shoal_protocol::absorb::{Absorb, Absorbed};

impl LeafCommand for AbsorbArgs {
    const PATH: &'static [&'static str] = &["absorb"];
    const EFFECT: Effect = Effect::Action;
    type Output = Absorbed;
}

pub(super) async fn run(ctx: &CommandContext<AbsorbArgs>, args: AbsorbArgs) -> Result<i32> {
    let space = (args.by_item.or(args.space)?).context("absorb takes the space to absorb")?;
    // Both are looked up and checked before a picker opens for either. The
    // daemon here absorbs a space of its own into another.
    let both = [Some(space), args.into].into_iter().flatten().collect();
    let mut both = ui::look_up_each_here(ctx, both).await?.into_iter();
    let (space, into) = (
        both.next().context("absorb takes the space to absorb")?,
        both.next(),
    );
    let request = Absorb {
        space: space.selected(ctx).await?,
        into: ui::LookedUp::maybe_selected(into, ctx).await?,
        method: args.method,
        message: args.message,
        discard_uncommitted: args.discard_uncommitted,
        force: args.force,
    };
    let absorbed = crate::client::removal::absorb(&ctx.paths, request).await?;
    super::links::print_warnings(&absorbed.warnings);
    let palette = Palette::stdout(ctx.json);
    ctx.emit(&report(&absorbed, &palette), absorbed)?;
    Ok(0)
}

fn report(absorbed: &Absorbed, palette: &Palette) -> String {
    let (space, into) = (&absorbed.space.name, &absorbed.into.name);
    let mut lines = vec![format!(
        "Absorbed {0} into {1}. Shoal is removing {0} in the background",
        palette.paint(Style::Heading, space),
        palette.paint(Style::Heading, into),
    )];
    if let Some(merge) = &absorbed.merge {
        let commits = match merge.commits.len() {
            1 => "1 commit".to_owned(),
            count => format!("{count} commits"),
        };
        lines.push(format!(
            "Merged {} ({commits}) into {} by {}",
            merge.branch, merge.into, merge.method
        ));
    }
    if absorbed.discarded {
        lines.push("Shoal skipped the code transfer. The original branch and checkpoint still contain the code".to_owned());
    }
    let links = (absorbed.links.issues.iter())
        .chain(&absorbed.links.prs)
        .chain(&absorbed.links.opened)
        .chain(&absorbed.links.related)
        .map(|item| item.url.to_string());
    let listed = [
        ("Uncommitted files carried over", absorbed.carried.clone()),
        ("Links moved", links.collect()),
        ("Files moved", absorbed.files.clone()),
        (
            "Threads moved",
            (absorbed.threads.iter())
                .map(|number| number.thread().to_string())
                .collect(),
        ),
        (
            "Moved up a level",
            (absorbed.children.iter())
                .map(|child| child.name.to_string())
                .collect(),
        ),
        (
            "Requests withdrawn",
            (absorbed.withdrawn.iter())
                .map(|number| number.approval().to_string())
                .collect(),
        ),
    ];
    for (what, items) in listed {
        if !items.is_empty() {
            lines.push(format!("{what}: {}", items.join(", ")));
        }
    }
    lines.join("\n")
}
