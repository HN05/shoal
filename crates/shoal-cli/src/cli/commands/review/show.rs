use crate::cli::args::changes::ReviewLsArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use anyhow::Result;

use crate::client::reviews;
use crate::{
    cli::{
        context::Context,
        output::{Palette, Style},
        ui::{self, Fallback},
    },
    reviews::{Author, Publication, Review, ReviewState, ReviewTarget, Severity},
};

use super::Numbered;
use shoal_protocol::{space_names::SpaceSelector, threads::Thread};

/// List the reviews of the space, a chat's those of its linked PRs, else
/// the repository's, else every one, newest first.
impl LeafCommand for ReviewLsArgs {
    const PATH: &'static [&'static str] = &["review", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Review>;
}

pub(in crate::cli::commands) async fn list(
    ctx: &CommandContext<ReviewLsArgs>,
    workspace: Option<SpaceSelector>,
    repository: Option<String>,
) -> Result<i32> {
    let space = match (workspace, &repository) {
        (Some(space), _) => Some(space),
        (None, Some(_)) => None,
        (None, None) => ui::space_here(ctx).await.ok().flatten(),
    };
    let repository = match repository {
        Some(repository) => Some(ui::named_repository(ctx, repository).await?),
        None => None,
    };
    let reviews = reviews::list(space, repository).send(&ctx.paths).await?;
    ctx.show(reviews, |reviews| render_list(reviews, ctx.json))?;
    Ok(0)
}

/// `review`, else the latest review of the workspace `workspace` names.
pub(in crate::cli::commands) async fn view<C: Prints<Review>>(
    ctx: &CommandContext<C>,
    review: Option<Numbered>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let (workspace, number) = selected(ctx, review, workspace).await?;
    let review = reviews::show(Some(workspace), number)
        .send(&ctx.paths)
        .await?;
    ctx.show(review, |review| render(review, Palette::stdout(ctx.json)))?;
    Ok(0)
}

/// The wait outlasts a daemon restart, and the installed release runs it
/// again after an update.
pub(in crate::cli::commands) async fn watch<C: Prints<Review>>(
    ctx: &CommandContext<C>,
    review: Option<Numbered>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let (workspace, number) = selected(ctx, review, workspace).await?;
    let ended = reviews::await_ended(&ctx.paths, Some(workspace.clone()), number).await?;
    let review = reviews::show(Some(workspace), Some(ended))
        .send(&ctx.paths)
        .await?;
    ctx.show(review, |review| render(review, Palette::stdout(ctx.json)))?;
    Ok(0)
}

/// A lookup that fails leaves it out.
pub(in crate::cli::commands) async fn latest(
    ctx: &Context,
    workspace: SpaceSelector,
) -> Option<Review> {
    reviews::show(Some(workspace), None)
        .send(&ctx.paths)
        .await
        .ok()
}

/// The selector of the latest review of the workspace `workspace` names,
/// or of one picked.
pub(in crate::cli::commands) async fn latest_selector(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
) -> Result<shoal_selectors::Selector> {
    let (workspace, number) = selected(ctx, None, workspace).await?;
    let review = reviews::show(Some(workspace), number);
    Ok(review.send(&ctx.paths).await?.selector())
}

/// The workspace and number of `review`, else the workspace `workspace`
/// names, or one picked, for its latest review.
async fn selected(
    ctx: &Context,
    review: Option<Numbered>,
    workspace: Option<SpaceSelector>,
) -> Result<(SpaceSelector, Option<u32>)> {
    Ok(match review {
        Some(review) => (review.workspace, Some(review.number)),
        None => {
            let picker = Fallback::Picker(&super::showing());
            (ui::select_workspace(ctx, workspace, picker).await?, None)
        }
    })
}

fn render_list(reviews: &[Review], json: bool) {
    let palette = Palette::stdout(json);
    if reviews.is_empty() {
        outln!("No reviews.");
        return;
    }
    let width = (reviews.iter())
        .map(|review| review.selector().to_string().len())
        .max()
        .unwrap_or_default();
    for review in reviews {
        let unresolved = review.unresolved().count();
        let unresolved = match unresolved {
            0 => String::new(),
            count => format!(", {count} unresolved"),
        };
        let outdated = match review.outdated {
            Some(true) => " (outdated)",
            _ => "",
        };
        let status = palette.paint(state_style(review), review.status());
        outln!(
            "{:<width$}  {}  {status}{unresolved}{outdated}  {}",
            review.selector().to_string(),
            review.workspace,
            reviewed_by(review)
        );
    }
}

pub(in crate::cli::commands) fn render(review: &Review, palette: Palette) {
    let heading = format!("{} of {}", review.selector(), review.workspace);
    outln!("{}", palette.paint(Style::Heading, heading));
    outln!(
        "State:    {}",
        palette.paint(state_style(review), review.status())
    );
    match &review.target {
        ReviewTarget::Workspace => outln!("Target:   committed changes"),
        ReviewTarget::Pr { url, .. } => outln!("Target:   {url}"),
    }
    outln!("Reviewer: {}", reviewed_by(review));
    if let (Some(head), Some(base)) = (&review.head, &review.base) {
        let outdated = match review.outdated {
            Some(true) => ", outdated",
            _ => "",
        };
        outln!(
            "Commit:   {} against {}{outdated}",
            head.short(),
            base.short()
        );
    }
    let took = review.duration().map_or_else(String::new, |took| {
        format!(", took {}", crate::cli::ui::duration_label(took))
    });
    outln!("Started:  {}{took}", review.created_at.local_minutes());
    if let Some(verdict) = review.verdict {
        outln!("Verdict:  {verdict}");
    }
    if let Some(influence) = influence_line(review) {
        let style = match review.steered() {
            true => Style::Warning,
            false => Style::Muted,
        };
        outln!("Influence: {}", palette.paint(style, influence));
    }
    match &review.published {
        Some(Publication::Published { url }) => outln!("Published: {url}"),
        Some(Publication::Sending { url }) => outln!(
            "Published: {}",
            palette.paint(Style::Warning, format!("{url}, unconfirmed"))
        ),
        Some(Publication::Failed { error }) => outln!(
            "Published: {}",
            palette.paint(Style::Warning, format!("not published: {error}"))
        ),
        None => {}
    }
    if let Some(summary) = &review.summary {
        outln!();
        print_indented(summary, 2);
    }
    if matches!(review.state, ReviewState::Finished | ReviewState::Pending) {
        let unresolved = review.unresolved().count();
        let threads = match review.reviewer() {
            Some(_) => "Findings",
            None => "Comments",
        };
        outln!();
        outln!(
            "{threads}: {}, {unresolved} unresolved",
            review.threads.len()
        );
        for thread in &review.threads {
            render_thread(thread, palette);
        }
    }
    if !review.reopened.is_empty() {
        outln!();
        outln!("Reopened, still present: {}", review.reopened.len());
        for thread in &review.reopened {
            render_thread(thread, palette);
        }
    }
}

fn render_thread(thread: &Thread, palette: Palette) {
    let severity = thread.finding.and_then(|finding| finding.severity);
    let style = match severity {
        Some(Severity::Blocker) => Style::Error,
        Some(Severity::ShouldFix) => Style::Warning,
        Some(Severity::Nit) | None => Style::Muted,
    };
    let severity = severity.map_or("", Severity::as_str);
    let place = thread.about().map_or_else(String::new, |code| code.place());
    let outcome = (thread.resolution.as_ref()).map_or_else(
        || "unresolved".to_owned(),
        |resolution| resolution.outcome.describe(),
    );
    outln!(
        "  {} · {} · {place} · {outcome}",
        thread.number.thread(),
        palette.paint(style, severity),
    );
    outln!("    {}", thread.one_line());
    for post in thread.posts.iter().filter(|post| post.speaks()) {
        outln!(
            "    {}, {}:",
            post.author(),
            post.created_at.local_minutes()
        );
        print_indented(&post.rendered_text(), 6);
    }
}

fn reviewed_by(review: &Review) -> String {
    match &review.author {
        Author::Reviewer { space, agent } => format!("{agent} in {}", space.label()),
        author => author.label(),
    }
}

fn state_style(review: &Review) -> Style {
    match review.state {
        ReviewState::Pending => Style::Active,
        ReviewState::Finished if review.unresolved().next().is_some() => Style::Attention,
        ReviewState::Finished => Style::Success,
        ReviewState::Cancelled => Style::Muted,
    }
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

/// The influences on `review`'s reviewer, saying that it attests nothing
/// while one lacks the user's vouch; none without any.
fn influence_line(review: &Review) -> Option<String> {
    let influenced = review.influenced()?;
    Some(match review.steered() {
        true => format!("{influenced}; attests nothing"),
        false => influenced,
    })
}

#[cfg(test)]
mod tests;
