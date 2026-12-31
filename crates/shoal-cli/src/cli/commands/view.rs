use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use crate::client::output::items::Viewed;
use anyhow::{Result, ensure};
use shoal_protocol::links::issue::Worker;

use super::{ci, links, overview, path_views::Asked};
use crate::client::output::view::{Details, EntityView, RunRead, ShownItem, ShownRun, Views};
use crate::{
    cli::{
        args::items::{ItemArgs, ItemWord, ViewArgs},
        client,
        context::Context,
        desktop,
        output::{self, Palette, Style},
    },
    client::{overviews, view_paths, views},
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
    if args.schema {
        return super::schemas::show(ctx, args.items.item, args.more).await;
    }
    let flags = [
        (args.pick, "--pick"),
        (args.live, "--live"),
        (args.layout.summary, "--summary"),
    ];
    if let Some((_, flag)) = flags.into_iter().find(|(given, _)| *given) {
        let mut paths = summarized::paths(ctx, &args.items, flag).await?;
        ensure!(
            args.more.is_empty() || matches!(args.items.item, Some(ItemWord::Paths(_))),
            "only paths take more paths, as in view m/name m/memory/free"
        );
        paths.extend(args.more.iter().flat_map(|more| more.0.clone()));
        return match (args.pick, args.live) {
            (true, _) => super::path_views::pick::show(ctx, paths, asked(args)).await,
            (_, true) => super::path_views::live::show(ctx, paths, asked(args)).await,
            (false, false) => super::path_views::show(ctx, paths, asked(args)).await,
        };
    }
    if let Some(ItemWord::Labels(target)) = args.items.item {
        ensure!(
            args.check.is_none()
                && args.job.is_none()
                && !args.web
                && !args.no_comments
                && args.limit.is_none()
                && args.after.is_none()
                && args.repo.name.is_none()
                && !args.layout.full,
            "view labels takes only a target and --space"
        );
        let context = match args.items.space {
            Some(space) => Some(crate::cli::ui::space_of(ctx, space).await?),
            None => crate::cli::ui::space_here(ctx).await?,
        };
        let directory = crate::cli::ui::current_directory()?;
        let query =
            view_paths::labels_query(&ctx.paths, target.as_deref(), directory.as_deref()).await?;
        let report = overviews::labels(&ctx.paths, query, context, directory).await?;
        ctx.show(report, super::entity_labels::render)?;
        return Ok(0);
    }
    if matches!(args.items.item, Some(ItemWord::Watches)) {
        ensure!(
            args.check.is_none()
                && args.job.is_none()
                && !args.web
                && !args.no_comments
                && args.limit.is_none()
                && args.after.is_none()
                && args.repo.name.is_none()
                && args.more.is_empty()
                && !args.layout.full,
            "view watches takes only --space"
        );
        return super::watches::list(ctx, args.items.space).await;
    }
    if let Some(ItemWord::Paths(paths)) = &args.items.item {
        let mut paths = paths.clone();
        ensure!(
            args.check.is_none() && args.job.is_none() && !args.web,
            "paths take none of --check, --job and --web"
        );
        paths.extend(args.more.iter().flat_map(|more| more.0.clone()));
        return super::path_views::show(ctx, paths, asked(args)).await;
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
    ensure!(
        job.is_none() || args.items.selects_ci(),
        "--job reads a CI run's job: view ci2765 --job NAME"
    );
    let one_run = matches!(&args.items.item, Some(ItemWord::Item(_))) && args.items.selects_ci();
    if one_run || job.is_some() {
        ensure!(
            args.check.is_none(),
            "use --check for a PR check or --job for a CI job"
        );
        if let Some(job) = job {
            return ci::job_log(ctx, args.items, args.repo.name, job).await;
        }
        if args.web {
            return ci::open_run(ctx, args.items, args.repo.name).await;
        }
    }
    let repo = args.repo.name;
    if args.web {
        open(ctx, args.items, repo).await
    } else {
        view(ctx, args.items, repo, args.no_comments, args.check).await
    }
}

fn asked(args: ViewArgs) -> Asked {
    Asked {
        layout: args.layout.layout(),
        space: args.items.space,
        repository: args.repo.name,
        limit: args.limit,
        after: args.after,
        comments: !args.no_comments,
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
        views.extend(latest.map(EntityView::from));
    }
    let failed = views.iter().any(EntityView::failed);
    ctx.show(Views::from(views), |views| render_views(views, ctx.json))?;
    Ok(i32::from(failed))
}

fn render_views(views: &Views, json: bool) {
    let palette = Palette::stdout(json);
    let emoji = output::stdout_shows_emoji(json);
    for (index, view) in views.views.iter().enumerate() {
        if index > 0 {
            outln!();
        }
        render_entity(view, palette, emoji);
    }
}

/// The entity's details, then the paths from it that they do not list.
pub(super) fn render_entity(view: &EntityView, palette: Palette, emoji: bool) {
    let Some(details) = &view.details else {
        return;
    };
    render_details(details, palette, emoji);
    if let Some(paths) = other_paths(view) {
        outln!("{}", palette.paint(Style::Muted, paths));
    }
}

fn other_paths(view: &EntityView) -> Option<String> {
    let listed = match &view.details {
        Some(Details::Overview(overview)) => overview::listed_paths(overview),
        _ => Vec::new(),
    };
    let others: Vec<&str> = (view.paths.iter())
        .filter(|path| !listed.contains(path))
        .map(String::as_str)
        .collect();
    (!others.is_empty()).then(|| format!("Other paths: {}", others.join(", ")))
}

fn render_details(details: &Details, palette: Palette, emoji: bool) {
    match details {
        Details::Overview(shown) => {
            let now = shoal_protocol::time::UnixTime::now();
            for line in overview::overview_lines(shown, palette, now) {
                outln!("{line}");
            }
        }
        Details::Item(item) => render(item, palette, emoji),
        Details::Run(run) => render_run(run, palette),
        Details::Thread(thread) => outln!("{}", super::threads::details(thread, palette)),
        Details::Review(review) => super::review::show::render(review, palette),
        Details::Unread { error } => {
            outln!(
                "{}",
                palette.paint(Style::Warning, format!("not read: {error}"))
            );
        }
    }
}

fn render_run(shown: &ShownRun, palette: Palette) {
    match &shown.read {
        RunRead::Read(view) => ci::render_run(view, &shown.relations),
        RunRead::Failed { url, errors } => {
            outln!("Run:      {url}");
            render_relations(&shown.relations);
            for error in errors {
                outln!("{}", palette.paint(Style::Warning, error));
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

pub(super) mod summarized;

#[cfg(test)]
mod tests;
