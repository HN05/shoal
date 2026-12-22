use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use crate::client::output::items::Viewed;
use anyhow::{Result, ensure};
use shoal_protocol::links::issue::Worker;

use super::{ci, links};
use crate::client::output::view::{RunRead, Shown, ShownItem, ShownReview, ShownRun};
use crate::{
    cli::{
        args::items::{ItemArgs, ItemWord, ViewArgs},
        client,
        context::Context,
        desktop,
        output::{self, Palette, Style},
    },
    client::{overviews, views},
    forge::{
        ci::{checks::CheckLog, run_view::JobRef},
        items::link::Selection,
    },
    item_text::{self, Reactions},
    model::Relation,
    protocol::{ItemContext, RepoTarget},
};

impl LeafCommand for ViewArgs {
    const PATH: &'static [&'static str] = &["view"];
    const EFFECT: Effect = Effect::Read;
    type Output = Viewed;
}

pub(super) async fn show(ctx: &CommandContext<ViewArgs>, args: ViewArgs) -> Result<i32> {
    if let Some(ItemWord::Labels(target)) = args.items.item {
        ensure!(
            args.check.is_none()
                && args.job.is_none()
                && !args.web
                && !args.no_comments
                && args.limit.is_none()
                && args.after.is_none()
                && args.repo.name.is_none(),
            "view labels takes only a target and --space"
        );
        let context = match args.items.space {
            Some(space) => Some(crate::cli::ui::space_of(ctx, space).await?),
            None => crate::cli::ui::space_here(ctx).await?,
        };
        let query = super::entity_labels::query(ctx, target).await?;
        let report = overviews::labels(
            &ctx.paths,
            query,
            context,
            crate::cli::ui::current_directory()?,
        )
        .await?;
        ctx.show(report, super::entity_labels::render)?;
        return Ok(0);
    }
    if let Some(ItemWord::Paths(mut paths)) = args.items.item {
        ensure!(
            args.check.is_none() && args.job.is_none() && !args.web && !args.no_comments,
            "paths take none of --check, --job, --web and --no-comments"
        );
        paths.extend(args.more.into_iter().flat_map(|more| more.0));
        let page = super::overview::Page {
            limit: args.limit,
            after: args.after,
        };
        let (space, repository) = (args.items.space, args.repo.name);
        return super::path_views::show(ctx, paths, space, repository, page).await;
    }
    ensure!(
        args.more.is_empty(),
        "only paths take more paths, as in view m/name m/memory/free"
    );
    ensure!(
        args.limit.is_none() && args.after.is_none(),
        "--limit and --after page a section, as in view s12/diff --after src/a.rs"
    );
    let job = args.job.map(JobRef::Name);
    let one_run = matches!(&args.items.item, Some(ItemWord::Item(_)));
    if args.items.selects_ci() && (one_run || job.is_some()) {
        ensure!(
            args.check.is_none(),
            "use --check for a PR check or --job for a CI job"
        );
        return super::ci::view(ctx, args.items, args.repo.name, job, args.web).await;
    }
    ensure!(
        job.is_none(),
        "--job reads a CI run's job: view ci2765 --job NAME"
    );
    let repo = args.repo.name;
    if args.web {
        open(ctx, args.items, repo).await
    } else {
        view(ctx, args.items, repo, args.no_comments, args.check).await
    }
}

/// Exits 1 when an item could not be read; its error is in the output.
async fn view(
    ctx: &CommandContext<ViewArgs>,
    items: ItemArgs,
    repo: Option<String>,
    no_comments: bool,
    check: Option<String>,
) -> Result<i32> {
    // Plain `shoal view` in a workspace adds its latest review.
    let plain = items.item.is_none();
    if let Some(check) = check {
        let (target, selection) = links::select_in_context(ctx, items, repo).await?;
        return show_log(ctx, target, selection, check).await;
    }
    let (target, selection) = links::in_context(ctx, items, repo).await?;
    let read = views::read(&ctx.paths, target.clone(), selection, !no_comments);
    let mut views = ctx.progress("Reading items", read).await?;
    if plain
        && links::in_own_space(&target)
        && let Some(ItemContext::Space {
            space: workspace, ..
        }) = &target.context
    {
        let latest = super::review::show::latest(ctx, workspace.clone()).await;
        views.extend(latest.map(|review| {
            Shown::Review(ShownReview {
                kind: "review".into(),
                review: Box::new(review),
            })
        }));
    }
    let failed = views.iter().any(Shown::failed);
    ctx.show(views, |views| render_views(views, ctx.json))?;
    Ok(i32::from(failed))
}

/// Operations on the client type [`Shown`] that only the `shoal` command uses.
trait ShownExt {
    fn failed(&self) -> bool;
}

impl ShownExt for Shown {
    fn failed(&self) -> bool {
        match self {
            Self::Item(item) => item.view.details.is_none(),
            Self::Run(run) => matches!(run.read, RunRead::Failed { .. }),
            Self::Review(_) => false,
        }
    }
}

fn render_views(views: &[Shown], json: bool) {
    let palette = Palette::stdout(json);
    let emoji = output::stdout_shows_emoji(json);
    for (index, view) in views.iter().enumerate() {
        if index > 0 {
            outln!();
        }
        match view {
            Shown::Item(item) => render(item, palette, emoji),
            Shown::Review(shown) => super::review::show::render(&shown.review, palette),
            Shown::Run(ShownRun {
                read: RunRead::Read(view),
                relations,
                ..
            }) => ci::render_run(view, relations),
            Shown::Run(ShownRun {
                read: RunRead::Failed { url, errors },
                relations,
                ..
            }) => {
                outln!("Run:      {url}");
                render_relations(relations);
                for error in errors {
                    outln!("{}", palette.paint(Style::Warning, error));
                }
            }
        }
    }
}

/// Each URL is printed too, also when the opener fails, for a terminal
/// elsewhere. Workspace processes cannot.
async fn open(
    ctx: &CommandContext<ViewArgs>,
    items: ItemArgs,
    repo: Option<String>,
) -> Result<i32> {
    may_open_browser(ctx)?;
    let (target, selection) = links::select_in_context(ctx, items, repo).await?;
    let selected = client::select_items(&ctx.paths, target, selection, true).await?;
    open_urls(
        ctx,
        (selected.items.into_iter())
            .map(|item| item.url.to_string())
            .collect(),
    )
}

pub(super) fn open_urls<C: Prints<Vec<String>>>(
    ctx: &CommandContext<C>,
    urls: Vec<String>,
) -> Result<i32> {
    let failed = urls.iter().find_map(|url| desktop::open(url).err());
    ctx.show(urls, |urls| {
        for url in urls {
            outln!("{url}");
        }
    })?;
    failed.map_or(Ok(0), Err)
}

/// Refuse workspace processes, whose user may be elsewhere.
pub(super) fn may_open_browser(ctx: &Context) -> Result<()> {
    ensure!(
        !ctx.inherits_scope(),
        "workspace processes cannot open a browser; ask the user"
    );
    Ok(())
}

async fn show_log(
    ctx: &CommandContext<ViewArgs>,
    target: RepoTarget,
    selection: Selection,
    check: String,
) -> Result<i32> {
    let log: CheckLog = ctx
        .progress(
            "Reading check log",
            crate::client::ci::check_log(&ctx.paths, target, selection, check),
        )
        .await?;
    ctx.show(log, render_log)?;
    Ok(0)
}

pub(super) fn render_log(log: &CheckLog) {
    out!("{}", item_text::check_log(log));
}

fn render(item: &ShownItem, palette: Palette, emoji: bool) {
    let relations = relation_line(&item.relations);
    let workers =
        (worker_lines(&item.workers).into_iter()).map(|line| palette.paint(Style::Warning, &line));
    let notes: Vec<String> = relations.into_iter().chain(workers).collect();
    let shown = item_text::Shown {
        notes: &notes,
        reactions: Reactions::Shown { emoji },
    };
    out!("{}", item_text::item(&item.view, &shown, &palette));
}

pub(super) fn render_relations(relations: &[Relation]) {
    if let Some(line) = relation_line(relations) {
        outln!("{line}");
    }
}

fn relation_line(relations: &[Relation]) -> Option<String> {
    if relations.is_empty() {
        return None;
    }
    let names: Vec<_> = relations.iter().map(|relation| relation.as_str()).collect();
    Some(format!("Relation: {}", names.join(", ")))
}

fn worker_lines(workers: &[Worker]) -> Vec<String> {
    (workers.iter())
        .map(|worker| format!("Also worked by {worker}"))
        .collect()
}

#[cfg(test)]
mod tests;
