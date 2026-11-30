//! `shoal view`.
use crate::cli::{
    context::CommandContext,
    leaf::{LeafCommand, Prints},
};
use crate::client::output::items::Viewed;
use anyhow::{Result, ensure};
use shoal_protocol::links::issue::Worker;

use super::{ci, links};
use crate::client::output::view::{RunRead, Shown, ShownItem, ShownReview, ShownRun};
use crate::{
    cli::{
        args::items::{ItemArgs, ViewArgs},
        client,
        context::Context,
        desktop,
        output::{self, Palette, Style},
    },
    client::views,
    forge::{
        activity::view::{AutoMerge, Details, PrDetails, Review},
        ci::{checks::CheckLog, run_view::JobRef},
        items::{item::ItemState, link::Selection, reaction::Reaction, reference::ItemRef},
    },
    model::Relation,
    protocol::{ItemContext, RepoTarget},
};

impl LeafCommand for ViewArgs {
    const PATH: &'static [&'static str] = &["view"];
    type Output = Viewed;
}

pub(super) async fn show(ctx: &CommandContext<ViewArgs>, args: ViewArgs) -> Result<i32> {
    let job = args.job.map(JobRef::Name);
    if args.items.selects_ci() && (args.items.item.is_some() || job.is_some()) {
        ensure!(
            args.check.is_none(),
            "--check reads a PR's check; use --job for a run's"
        );
        return super::ci::view(ctx, args.items, args.repo.name, job, args.web).await;
    }
    ensure!(
        job.is_none(),
        "--job reads a CI run's job: view ci RUN --job NAME"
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
    let plain = items.kind_or_url.is_none();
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
        !crate::process::scoped::inherits_scope(&ctx.paths.state),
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
    outln!("{}: {}", log.url, log.name);
    if let Some(job) = &log.job_url {
        outln!("Job: {job}");
    }
    if let Some(step) = &log.failed_step {
        outln!("Failed step: {step}");
    }
    if log.truncated {
        outln!("[showing the last 8 KiB]");
    }
    out!("{}", log.text);
    if !log.text.ends_with('\n') {
        outln!();
    }
}

fn render(item: &ShownItem, palette: Palette, emoji: bool) {
    let view = &item.view;
    let kind = view.kind.title();
    match &view.details {
        Some(details) => {
            let heading = format!("{kind} #{}: {}", details.number, details.title);
            outln!("{}", palette.paint(Style::Heading, heading));
            outln!("URL:      {}", view.url);
            render_relations(&item.relations);
            render_workers(&item.workers, palette);
            render_details(&view.url, details, palette, emoji);
        }
        None => {
            outln!("{}", palette.paint(Style::Heading, kind));
            outln!("URL:      {}", view.url);
            render_relations(&item.relations);
            render_workers(&item.workers, palette);
        }
    }
    for log in &view.check_logs {
        outln!();
        render_log(log);
    }
    for error in &view.errors {
        outln!("{}", palette.paint(Style::Warning, error));
    }
}

pub(super) fn render_relations(relations: &[Relation]) {
    if !relations.is_empty() {
        let names: Vec<_> = relations.iter().map(|relation| relation.as_str()).collect();
        outln!("Relation: {}", names.join(", "));
    }
}

fn render_workers(workers: &[Worker], palette: Palette) {
    for line in worker_lines(workers) {
        outln!("{}", palette.paint(Style::Warning, &line));
    }
}

/// A line for each other worker of an issue, as `status` names them.
fn worker_lines(workers: &[Worker]) -> Vec<String> {
    (workers.iter())
        .map(|worker| format!("Also worked by {worker}"))
        .collect()
}

fn render_details(url: &ItemRef, details: &Details, palette: Palette, emoji: bool) {
    match &details.pr {
        Some(pr) => render_pr(url, details.state, pr, palette),
        None => outln!("State:    {}", details.state),
    }
    outln!("Author:   {}", details.author);
    outln!("Created:  {}", details.created_at);
    if !details.labels.is_empty() {
        outln!("Labels:   {}", details.labels.join(", "));
    }
    if !details.assignees.is_empty() {
        outln!("Assignees: {}", details.assignees.join(", "));
    }
    if let Some(milestone) = &details.milestone {
        outln!("Milestone: {milestone}");
    }
    render_reactions(&details.reactions, 0, emoji);
    if !details.body.trim().is_empty() {
        outln!();
        print_indented(&details.body, 2);
    }
    if let Some(comments) = &details.comments {
        outln!();
        outln!("Comments: {}", comments.len());
        for comment in comments {
            outln!(
                "  {} · {} · comment {}",
                comment.author,
                comment.created_at,
                comment.id
            );
            print_indented(&comment.body, 4);
            render_reactions(&comment.reactions, 4, emoji);
        }
    }
    if let Some(reviews) = &details.reviews {
        outln!();
        outln!("Reviews:  {}", reviews.len());
        for review in reviews {
            render_review(review, emoji);
        }
    }
}

fn render_pr(url: &ItemRef, state: ItemState, pr: &PrDetails, palette: Palette) {
    let conflicts = match pr.merge_conflicts {
        Some(true) => format!(", {}", palette.paint(Style::Error, "merge conflicts")),
        Some(false) => ", no merge conflicts".into(),
        None => String::new(),
    };
    let draft = if pr.draft { ", draft" } else { "" };
    let auto_merge = match pr.auto_merge {
        Some(AutoMerge {
            method: Some(method),
        }) => format!(", auto-merge ({method})"),
        Some(AutoMerge { method: None }) => ", auto-merge".into(),
        None => String::new(),
    };
    outln!("State:    {state}{draft}{conflicts}{auto_merge}");
    let behind = match pr.behind {
        Some(0) => ", up to date".into(),
        Some(1) => ", 1 commit behind".into(),
        Some(behind) => format!(", {behind} commits behind"),
        None => String::new(),
    };
    outln!("Branch:   {} → {}{behind}", pr.head, pr.base);
    if let Some(review) = pr.review {
        outln!("Review:   {}", palette.review_state(review));
    }
    if !pr.reviewers.is_empty() {
        outln!("Reviewers: {}", pr.reviewers.join(", "));
    }
    outln!("Checks:   {}", pr.checks.len());
    for check in &pr.checks {
        outln!("  {}: {}", check.name, palette.check_result(check.result));
    }
    if !pr.waiting_runs.is_empty() {
        let line = ci::waiting_runs_line(url, pr.waiting_runs.len());
        outln!("{}", palette.paint(Style::Warning, &line));
    }
}

fn render_review(review: &Review, emoji: bool) {
    outln!(
        "  {} · {} · {}",
        review.author,
        review.state,
        review.submitted_at
    );
    print_indented(&review.body, 4);
    for comment in &review.comments {
        let line = comment
            .line
            .map_or_else(String::new, |line| format!(":{line}"));
        let thread = if comment.thread == comment.id {
            String::new()
        } else {
            format!(" in thread {}", comment.thread)
        };
        let resolved = match comment.resolved {
            Some(true) => " · resolved",
            Some(false) => " · unresolved",
            None => "",
        };
        outln!(
            "    {}{line} · {} · {} · comment {}{thread}{resolved}",
            comment.path,
            comment.author,
            comment.created_at,
            comment.id
        );
        print_indented(&comment.body, 6);
        render_reactions(&comment.reactions, 6, emoji);
    }
}

/// One line with each reaction's count, marking those the viewer made.
fn render_reactions(reactions: &[Reaction], indent: usize, emoji: bool) {
    if reactions.is_empty() {
        return;
    }
    outln!(
        "{:indent$}Reactions: {}",
        "",
        reactions_text(reactions, emoji)
    );
}

fn reactions_text(reactions: &[Reaction], emoji: bool) -> String {
    let reactions: Vec<String> = reactions
        .iter()
        .map(|reaction| {
            let shown = emoji
                .then(|| reaction_emoji(&reaction.content))
                .flatten()
                .unwrap_or(&reaction.content);
            let own = if reaction.reacted { " (you)" } else { "" };
            format!("{shown} {}{own}", reaction.count)
        })
        .collect();
    reactions.join(", ")
}

/// The emoji of a reaction GitHub names `content`.
fn reaction_emoji(content: &str) -> Option<&'static str> {
    Some(match content {
        "+1" => "👍",
        "-1" => "👎",
        "laugh" => "😄",
        "hooray" => "🎉",
        "confused" => "😕",
        "heart" => "❤️",
        "rocket" => "🚀",
        "eyes" => "👀",
        _ => return None,
    })
}

fn print_indented(text: &str, indent: usize) {
    for line in text.trim_end().lines() {
        if line.trim().is_empty() {
            outln!();
        } else {
            outln!("{:indent$}{line}", "");
        }
    }
}

#[cfg(test)]
mod tests;
