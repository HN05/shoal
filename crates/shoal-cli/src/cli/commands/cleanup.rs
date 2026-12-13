use anyhow::{Context as _, Result, ensure};
use shoal_protocol::reach::Question;

use crate::{
    cli::{
        args::lifecycle::{
            CleanupArgs, CleanupBranchesArgs, CleanupCachesArgs, CleanupKind, CleanupSpacesArgs,
        },
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand, Prints},
        output::{Palette, Style},
        ui,
    },
    model::KeptBranch,
};
use shoal_protocol::cleanup::{Emptying, ManualCleanup, Pick, Selection};

use super::branches;
use crate::client::output::cleanup::Report;
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for CleanupArgs {
    const PATH: &'static [&'static str] = &["cleanup"];
    const EFFECT: Effect = Effect::Action;
    type Output = Report;
}

impl LeafCommand for CleanupSpacesArgs {
    const PATH: &'static [&'static str] = &["cleanup", "spaces"];
    const EFFECT: Effect = Effect::Action;
    type Output = Report;
}

impl LeafCommand for CleanupBranchesArgs {
    const PATH: &'static [&'static str] = &["cleanup", "branches"];
    const EFFECT: Effect = Effect::Action;
    type Output = Report;
}

impl LeafCommand for CleanupCachesArgs {
    const PATH: &'static [&'static str] = &["cleanup", "caches"];
    const EFFECT: Effect = Effect::Action;
    type Output = Report;
}

pub(super) async fn run(ctx: Context, kind: Option<CleanupKind>, args: CleanupArgs) -> Result<i32> {
    match kind {
        None => {
            let ctx = ctx.typed(&args);
            let report = everything(&ctx, &args).await?;
            show(&ctx, report)
        }
        Some(CleanupKind::Spaces(spaces)) => {
            // A dry run removes nothing, so it asks nothing either.
            let answer = Some(args.yes || args.dry_run);
            let ctx = ctx.answering(answer).typed(&spaces);
            // An unknown repository is refused before a picker asks for a space.
            if let Some(repo) = &args.repo {
                super::items::named_repository(&ctx, repo).await?;
            }
            let named = ui::given_spaces_here(&ctx, spaces.spaces, spaces.by_item).await?;
            let spaces = match named.is_empty() {
                true => Pick::All,
                false => Pick::Only(space_ids(&ctx, &named).await?),
            };
            let selection = selection(&args, spaces, Pick::None);
            let report = Report {
                cleanup: clean(&ctx, args.dry_run, selection).await?,
                branches: Vec::new(),
            };
            show(&ctx, report)
        }
        Some(CleanupKind::Caches(caches)) => {
            let ctx = ctx.typed(&caches);
            let selection = selection(&args, Pick::None, Pick::All);
            let report = Report {
                cleanup: clean(&ctx, args.dry_run, selection).await?,
                branches: Vec::new(),
            };
            show(&ctx, report)
        }
        Some(CleanupKind::Branches(named)) => {
            let ctx = ctx.typed(&named);
            let report = delete_branches(&ctx, &args, &named.names, named.all).await?;
            show(&ctx, report)
        }
    }
}

fn selection(args: &CleanupArgs, spaces: Pick, caches: Pick) -> Selection {
    Selection {
        spaces,
        caches,
        outputs: Pick::None,
        requester: std::process::id(),
        repository: args.repo.clone(),
    }
}

/// Cleanup requests select spaces by ID, since names repeat.
async fn space_ids(ctx: &Context, selectors: &[SpaceSelector]) -> Result<Vec<String>> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    (selectors.iter())
        .map(|selector| {
            let space = spaces
                .find(selector)
                .with_context(|| format!("no space {selector}"))?;
            Ok(space.id.to_string())
        })
        .collect()
}

async fn clean(ctx: &Context, dry_run: bool, selection: Selection) -> Result<ManualCleanup> {
    ctx.progress(
        "Cleaning up",
        crate::client::removal::clean_up(&ctx.paths, dry_run, selection),
    )
    .await
}

async fn everything(ctx: &Context, args: &CleanupArgs) -> Result<Report> {
    let listing = Report {
        cleanup: clean(ctx, true, selection(args, Pick::All, Pick::All)).await?,
        branches: branches::kept(ctx, args.repo.as_deref()).await?,
    };
    let choices = choices(&listing);
    if args.dry_run || !ctx.interactive() || choices.is_empty() {
        return Ok(listing);
    }
    let ids = ui::pick_many(ctx, "Clean up> ", choices)?;
    ensure!(!ids.is_empty(), "nothing selected");
    let picked = Picked::resolve(&ids, listing.branches);
    branches::confirm(ctx, &picked.branches, args.yes)?;
    let cleanup = if picked.spaces.is_empty() && picked.caches.is_empty() {
        ManualCleanup::default()
    } else {
        let selection = selection(args, Pick::Only(picked.spaces), Pick::Only(picked.caches));
        clean(ctx, false, selection).await?
    };
    Ok(Report {
        cleanup,
        branches: branches::delete(ctx, &picked.branches).await?,
    })
}

struct Picked {
    spaces: Vec<String>,
    caches: Vec<String>,
    branches: Vec<KeptBranch>,
}

impl Picked {
    fn resolve(ids: &[String], kept: Vec<KeptBranch>) -> Self {
        let chosen = |prefix: &str| -> Vec<String> {
            ids.iter()
                .filter_map(|id| id.strip_prefix(prefix))
                .map(str::to_owned)
                .collect()
        };
        let branches = chosen(BRANCH);
        Self {
            spaces: chosen(SPACE),
            caches: chosen(CACHES),
            branches: kept
                .into_iter()
                .enumerate()
                .filter(|(index, _)| branches.contains(&index.to_string()))
                .map(|(_, branch)| branch)
                .collect(),
        }
    }
}

async fn delete_branches(
    ctx: &Context,
    args: &CleanupArgs,
    names: &[String],
    all: bool,
) -> Result<Report> {
    let kept = branches::kept(ctx, args.repo.as_deref()).await?;
    let cleanup = ManualCleanup {
        dry_run: args.dry_run,
        ..ManualCleanup::default()
    };
    if args.dry_run {
        let branches = if names.is_empty() {
            kept
        } else {
            branches::select_named(kept, names)?
        };
        return Ok(Report { cleanup, branches });
    }
    let selected = branches::select(ctx, kept, names, all)?;
    branches::confirm(ctx, &selected, args.yes)?;
    Ok(Report {
        cleanup,
        branches: branches::delete(ctx, &selected).await?,
    })
}

const SPACE: &str = "space:";
const BRANCH: &str = "branch:";
const CACHES: &str = "caches:";

/// The picker's rows: the spaces to remove, kept branches, and caches
/// nothing is using, each labelled with its kind. Spaces and caches go by
/// ID, and a name another listed one shares carries its ID too.
fn choices(listing: &Report) -> Vec<(String, String)> {
    let removed = &listing.cleanup.removed;
    let spaces = (removed.iter().zip(&listing.cleanup.removed_ids)).map(|(name, id)| {
        let label = match removed.iter().filter(|other| *other == name).count() > 1 {
            true => format!("{name} ({id})"),
            false => name.clone(),
        };
        (format!("{SPACE}{id}"), format!("space      {label}"))
    });
    let branches = branches::lines(&listing.branches)
        .into_iter()
        .enumerate()
        .map(|(index, line)| (format!("{BRANCH}{index}"), format!("branch     {line}")));
    let caches = listing.cleanup.caches.iter().filter_map(|cleanup| {
        let Emptying::Emptied { caches } = &cleanup.emptying else {
            return None;
        };
        let shared = listing
            .cleanup
            .caches
            .iter()
            .filter(|other| other.repository == cleanup.repository)
            .count()
            > 1;
        let label = if shared {
            format!("{} ({})", cleanup.repository, cleanup.repository_id)
        } else {
            cleanup.repository.clone()
        };
        Some((
            format!("{CACHES}{}", cleanup.repository_id),
            format!("caches     {label}  {}", caches.join(", ")),
        ))
    });
    spaces.chain(branches).chain(caches).collect()
}

fn show<C: Prints<Report>>(ctx: &CommandContext<C>, report: Report) -> Result<i32> {
    let failed = (report.cleanup.caches.iter())
        .any(|caches| matches!(caches.emptying, Emptying::Failed { .. }));
    let code = match report.cleanup.retained.is_empty() && !failed {
        true => 0,
        false => 1,
    };
    ctx.show(report, |report| {
        let cleanup = &report.cleanup;
        if cleanup.dry_run {
            show_listing(report);
        } else {
            show_outcome(report, ctx.json);
        }
        show_kept(cleanup);
        let palette = Palette::stderr(ctx.json);
        for retained in &cleanup.retained {
            eprintln!(
                "{}",
                palette.paint(
                    Style::Error,
                    format!("Retained {}: {}", retained.space, retained.error)
                )
            );
        }
        for caches in &cleanup.caches {
            if let Emptying::Failed { error } = &caches.emptying {
                eprintln!(
                    "{}",
                    palette.paint(
                        Style::Error,
                        format!("Could not empty caches of {}: {error}", caches.repository)
                    )
                );
            }
        }
    })?;
    Ok(code)
}

fn show_listing(report: &Report) {
    let cleanup = &report.cleanup;
    let caches = |busy: bool| -> Vec<String> {
        cleanup
            .caches
            .iter()
            .filter_map(|cleanup| match &cleanup.emptying {
                Emptying::Emptied { caches } if !busy => Some((cleanup, caches)),
                Emptying::Busy { caches } if busy => Some((cleanup, caches)),
                _ => None,
            })
            .map(|(cleanup, caches)| format!("{}  {}", cleanup.repository, caches.join(", ")))
            .collect()
    };
    let groups = [
        ("Spaces to remove", cleanup.removed.clone()),
        ("Kept branches", branches::lines(&report.branches)),
        ("Caches to empty", caches(false)),
        ("Caches in use", caches(true)),
    ];
    if groups[..3].iter().all(|(_, lines)| lines.is_empty()) {
        outln!("Nothing to clean up");
    }
    for (heading, lines) in groups {
        if lines.is_empty() {
            continue;
        }
        outln!("{heading}:");
        for line in lines {
            outln!("  {line}");
        }
    }
}

fn show_outcome(report: &Report, json: bool) {
    let cleanup = &report.cleanup;
    let palette = Palette::stdout(json);
    let mut done = cleanup
        .removed
        .iter()
        .map(|name| format!("Removed {name}"))
        .chain(
            report
                .branches
                .iter()
                .map(|kept| format!("Deleted branch {} in {}", kept.branch, kept.repository)),
        )
        .chain(
            cleanup
                .caches
                .iter()
                .filter_map(|caches| match &caches.emptying {
                    Emptying::Emptied { caches: names } => Some(format!(
                        "Emptied caches of {}: {}",
                        caches.repository,
                        names.join(", ")
                    )),
                    _ => None,
                }),
        )
        .peekable();
    if done.peek().is_none() && cleanup.retained.is_empty() {
        outln!("Nothing to clean up");
    }
    for line in done {
        outln!("{}", palette.paint(Style::Success, line));
    }
    for caches in &cleanup.caches {
        if let Emptying::Busy { caches: names } = &caches.emptying {
            outln!(
                "Kept caches of {}: {} (an execution or seed build is running)",
                caches.repository,
                names.join(", ")
            );
        }
    }
}

fn show_kept(cleanup: &ManualCleanup) {
    if cleanup.kept.is_empty() {
        return;
    }
    outln!("Kept spaces:");
    let width = cleanup
        .kept
        .iter()
        .map(|kept| shoal_text::width(&kept.space))
        .max()
        .unwrap_or(0);
    for kept in &cleanup.kept {
        outln!("  {}  {}", shoal_text::pad(&kept.space, width), kept.reason);
    }
}
