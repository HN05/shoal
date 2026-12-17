use crate::cli::args::space_arg::SpaceArg;
use crate::cli::ui::Acting;
use crate::cli::{
    args::changes::{IssueOpenArgs, PrOpenArgs},
    context::CommandContext,
    leaf::Prints,
};
use anyhow::Result;

use crate::forge::items::dependency::blocker_lines;
use crate::forge::items::reference::ItemInput;

use super::{content::read_content, context::select_open_context};
use crate::{
    cli::{args::changes::OpenPullArgs, commands::operations, context::Context, ui},
    forge::items::{
        create::{NewIssue, PullOptions},
        item::Opened,
    },
    protocol::operations::OperationRef,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    approvals::Target,
    links::{OpenOutcome, Proposed},
};

pub(super) async fn open_pr(
    ctx: &CommandContext<PrOpenArgs>,
    workspace: Option<SpaceSelector>,
    options: PullOptions,
) -> Result<i32> {
    let workspace = ui::select_worktree(ctx, workspace, &opening_pull(), Some("Open a PR")).await?;
    let opened = match publish(ctx, workspace, options).await? {
        OpenOutcome::Opened(opened) => *opened,
        OpenOutcome::Proposed(proposed) => return report_proposed(ctx, "PR", &proposed),
    };
    print_warnings(&opened);
    let outcome = if opened.created {
        "PR opened"
    } else {
        "Open PR found"
    };
    let message = if opened.linked {
        format!(
            "{outcome} and linked: {}\nRun shoal watch pr for updates and shoal done once no work is left.",
            opened.item.url
        )
    } else {
        format!("{outcome}: {}", opened.item.url)
    };
    ctx.emit(&message, opened)?;
    Ok(0)
}

/// Start pushing the branch of `workspace` and opening its PR with
/// `options`, its worker in this process's environment without its
/// secrets, and follow the operation to its end.
pub(super) async fn publish(
    ctx: &Context,
    workspace: SpaceSelector,
    options: PullOptions,
) -> Result<OpenOutcome> {
    let env = Some(crate::env::without_secrets(&ctx.env));
    let starting = crate::client::operations::start_pull_opening(workspace, options, env);
    let started = starting.send(&ctx.paths).await?;
    operations::follow_started(ctx, OperationRef::here(started.id)).await
}

pub(super) async fn open_issue(
    ctx: &CommandContext<IssueOpenArgs>,
    space: Option<SpaceArg>,
    issue: NewIssue,
    repository: Option<String>,
    link: bool,
    blockers: Vec<ItemInput>,
) -> Result<i32> {
    let target = select_open_context(ctx, space, repository, &opening_issue()).await?;
    let outcome = (crate::client::items::open_issue(target, issue, link, blockers))
        .send(&ctx.paths)
        .await?;
    let opened = match outcome {
        OpenOutcome::Opened(opened) => *opened,
        OpenOutcome::Proposed(proposed) => return report_proposed(ctx, "Issue", &proposed),
    };
    print_warnings(&opened);
    let linked = if opened.linked { " and linked" } else { "" };
    let mut text = format!("Issue opened{linked}: {}", opened.item.url);
    if !opened.blockers.is_empty() {
        text += "\nBlockers:";
    }
    for line in blocker_lines(&opened.blockers) {
        text += &format!("\n{line}");
    }
    ctx.emit(&text, opened)?;
    Ok(0)
}

/// The repository requires approval of the `item` or of its push: the
/// agent continues its work and hears the decision as a message.
pub(super) fn report_proposed<C: Prints<Proposed>>(
    ctx: &CommandContext<C>,
    item: &str,
    proposed: &Proposed,
) -> Result<i32> {
    let request = &proposed.proposed;
    let (kind, decides) = match (&request.target, request.pending_push()) {
        (Target::Push, _) => ("Push", "pushes it"),
        (_, Some(_)) => (item, "pushes the branch and opens it"),
        (_, None) => (item, "opens it"),
    };
    ctx.emit(
        &format!(
            "{kind} proposed for approval {}: the user decides whether Shoal {decides}, and the decision arrives as a message.",
            request.number.approval()
        ),
        proposed.clone(),
    )?;
    Ok(0)
}

pub(super) fn print_warnings(opened: &Opened) {
    for warning in &opened.warnings {
        eprintln!("{warning}");
    }
}

pub(super) fn pull_options(pull: OpenPullArgs) -> Result<PullOptions> {
    let (body, attachments) = read_content(pull.body, pull.files)?;
    Ok(PullOptions {
        title: pull.title,
        body,
        base: pull.base,
        draft: (pull.draft || pull.no_draft).then_some(pull.draft),
        labels: pull.labels,
        reviewers: pull.reviewers,
        assignees: pull.assignees,
        milestone: pull.milestone,
        attachments,
    })
}

/// An operation that pushes from the worktree on this machine. How the PR opens
/// decides nothing of which workspaces it reaches.
pub(in crate::cli::commands) fn opening_pull() -> Acting {
    Acting::request(|workspace| {
        crate::client::operations::start_pull_opening(workspace, Default::default(), None)
    })
}

/// The issue decides nothing of which spaces it reaches.
pub(in crate::cli::commands) fn opening_issue() -> Acting {
    super::in_context(|target| {
        crate::client::items::open_issue(target, NewIssue::default(), false, Vec::new())
    })
}
