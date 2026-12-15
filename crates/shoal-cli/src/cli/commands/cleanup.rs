use anyhow::{Context as _, Result, ensure};
use shoal_protocol::reach::Question;

use crate::{
    cli::{
        args::lifecycle::{
            CleanupArgs, CleanupBranchesArgs, CleanupCachesArgs, CleanupKind, CleanupOutputsArgs,
            CleanupSpacesArgs,
        },
        context::Context,
        leaf::{Effect, LeafCommand},
        ui,
    },
    model::KeptBranch,
};
use shoal_protocol::cleanup::{Emptying, ManualCleanup, Pick, Selection};

use super::branches;
use crate::client::output::cleanup::Report;
use shoal_protocol::space_names::SpaceSelector;

mod machine;
mod outputs;
mod recovery;
mod render;
use render::show;

impl LeafCommand for CleanupArgs {
    const PATH: &'static [&'static str] = &["cleanup"];
    const EFFECT: Effect = Effect::Action;
    type Output = Report;
}

impl LeafCommand for CleanupOutputsArgs {
    const PATH: &'static [&'static str] = &["cleanup", "outputs"];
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
            let ctx = ctx.answering(Some(args.yes || args.dry_run)).typed(&spaces);
            let pick = space_pick(&ctx, &args, spaces.spaces, spaces.by_item, space_ids).await?;
            run_selection(&ctx, &args, selection(&args, pick, Pick::None, Pick::None)).await
        }
        Some(CleanupKind::Outputs(outputs)) => {
            let ctx = ctx
                .answering(Some(args.yes || args.dry_run))
                .typed(&outputs);
            if let Some(machine) = outputs.machine {
                let given = ui::given_spaces(&ctx, outputs.spaces, outputs.by_item).await?;
                let resource = machine::Resource::Outputs(output_ids(&ctx, &given).await?);
                return machine::run(&ctx, &args, machine, resource).await;
            }
            let pick = space_pick(&ctx, &args, outputs.spaces, outputs.by_item, output_ids).await?;
            run_selection(&ctx, &args, selection(&args, Pick::None, Pick::None, pick)).await
        }
        Some(CleanupKind::Caches(caches)) => {
            let ctx = ctx.typed(&caches);
            if let Some(machine) = caches.machine {
                return machine::run(&ctx, &args, machine, machine::Resource::Caches).await;
            }
            run_selection(
                &ctx,
                &args,
                selection(&args, Pick::None, Pick::All, Pick::None),
            )
            .await
        }
        Some(CleanupKind::Branches(named)) => {
            let ctx = ctx.typed(&named);
            let report = delete_branches(&ctx, &args, &named.names, named.all).await?;
            show(&ctx, report)
        }
    }
}

async fn run_selection<C: crate::cli::leaf::Prints<Report>>(
    ctx: &crate::cli::context::CommandContext<C>,
    args: &CleanupArgs,
    selection: Selection,
) -> Result<i32> {
    let cleanup = clean(ctx, args.dry_run, selection).await?;
    show(
        ctx,
        Report {
            cleanup,
            branches: Vec::new(),
        },
    )
}

async fn space_pick(
    ctx: &Context,
    args: &CleanupArgs,
    spaces: Vec<crate::cli::args::space_arg::SpaceArg>,
    by_item: crate::cli::args::space_arg::ItemSpace,
    resolve: impl AsyncFnOnce(&Context, &[SpaceSelector]) -> Result<Vec<shoal_ids::space_ids::SpaceId>>,
) -> Result<Pick> {
    if let Some(repo) = &args.repo {
        super::items::named_repository(ctx, repo).await?;
    }
    let named = ui::given_spaces_here(ctx, spaces, by_item).await?;
    if named.is_empty() {
        Ok(Pick::All)
    } else {
        Ok(Pick::Only(
            resolve(ctx, &named)
                .await?
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
        ))
    }
}

fn selection(args: &CleanupArgs, spaces: Pick, caches: Pick, outputs: Pick) -> Selection {
    Selection {
        spaces,
        caches,
        outputs,
        requester: std::process::id(),
        repository: args.repo.clone(),
    }
}

async fn output_ids(
    ctx: &Context,
    selectors: &[SpaceSelector],
) -> Result<Vec<shoal_ids::space_ids::SpaceId>> {
    let mut ids = Vec::new();
    for selector in selectors {
        let located = crate::client::spaces::locate(&ctx.paths, selector.clone()).await?;
        ids.push(located.id().clone());
    }
    Ok(ids)
}

async fn space_ids(
    ctx: &Context,
    selectors: &[SpaceSelector],
) -> Result<Vec<shoal_ids::space_ids::SpaceId>> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    (selectors.iter())
        .map(|selector| {
            let space = spaces
                .find(selector)
                .with_context(|| format!("no space {selector}"))?;
            Ok(space.id.clone())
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
        cleanup: clean(ctx, true, selection(args, Pick::All, Pick::All, Pick::All)).await?,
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
    let cleanup =
        if picked.spaces.is_empty() && picked.caches.is_empty() && picked.outputs.is_empty() {
            ManualCleanup::default()
        } else {
            let selection = selection(
                args,
                picked_items(picked.spaces),
                picked_items(picked.caches),
                picked_items(picked.outputs),
            );
            clean(ctx, false, selection).await?
        };
    Ok(Report {
        cleanup,
        branches: branches::delete(ctx, &picked.branches).await?,
    })
}

fn picked_items(ids: Vec<String>) -> Pick {
    if ids.is_empty() {
        Pick::None
    } else {
        Pick::Only(ids)
    }
}

struct Picked {
    spaces: Vec<String>,
    caches: Vec<String>,
    outputs: Vec<String>,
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
            outputs: chosen(OUTPUTS),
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
const OUTPUTS: &str = "outputs:";
const CACHES: &str = "caches:";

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
    spaces
        .chain(branches)
        .chain(caches)
        .chain(outputs::choices(&listing.cleanup))
        .collect()
}
