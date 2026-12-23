use crate::cli::args::ci::{CiApproveArgs, CiCancelArgs, CiRerunArgs, RunArgs as CiRunArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use crate::client::output::forge::CiActOutcome;
use crate::forge::ci::{CiActed, run_action::RunActed};
use anyhow::Result;
use std::collections::BTreeMap;

use crate::client::ci;
use crate::{
    cli::{
        args::ci::{RunArgs, Subject, Target},
        commands::items::{in_context, select_item_target},
        context::Context,
        ui::{self, Acting},
    },
    forge::{
        ci::{CiAction, approval::RunsApproved, run::StartedRun},
        items::reference::ItemInput,
    },
    protocol::{ApprovedRuns, ItemContext, RepoTarget},
};
use shoal_forge::ci::{run::validate_run, workflow::is_workflow_url};

impl LeafCommand for CiRunArgs {
    const PATH: &'static [&'static str] = &["ci", "run"];
    const EFFECT: Effect = Effect::Action;
    type Output = crate::forge::ci::run::StartedRun;
}

impl LeafCommand for CiRerunArgs {
    const PATH: &'static [&'static str] = &["ci", "rerun"];
    const EFFECT: Effect = Effect::Action;
    type Output = CiActOutcome;
}

impl LeafCommand for CiCancelArgs {
    const PATH: &'static [&'static str] = &["ci", "cancel"];
    const EFFECT: Effect = Effect::Action;
    type Output = CiActOutcome;
}

impl LeafCommand for CiApproveArgs {
    const PATH: &'static [&'static str] = &["ci", "approve"];
    const EFFECT: Effect = Effect::Action;
    type Output = crate::forge::ci::approval::RunsApproved;
}

pub(super) async fn start(ctx: &CommandContext<CiRunArgs>, args: RunArgs) -> Result<i32> {
    // Refuse bad arguments before the workspace picker asks for anything.
    validate_run(args.workflow.as_deref(), args.branch.as_deref())?;
    let url = args.workflow.as_deref().is_some_and(is_workflow_url);
    let inputs: BTreeMap<_, _> = args.inputs.into_iter().collect();
    let starting = {
        let (workflow, branch, inputs) =
            (args.workflow.clone(), args.branch.clone(), inputs.clone());
        in_context(move |target| {
            ci::start(target, workflow.clone(), branch.clone(), inputs.clone())
        })
    };
    let space = ui::given_space(ctx, args.space, args.by_item).await?;
    let target = super::workflow_target(ctx, space, args.repo.name, url, &starting).await?;
    let follow = follow_hint(target.context.as_ref(), url);
    let started = (ci::start(target, args.workflow, args.branch, inputs))
        .send(&ctx.paths)
        .await?;
    for warning in &started.warnings {
        eprintln!("{warning}");
    }
    ctx.emit(&started_text(&started, follow), started)?;
    Ok(0)
}

pub(super) async fn act<C: Prints<RunActed> + Prints<CiActed>>(
    ctx: &CommandContext<C>,
    target: Target,
    action: CiAction,
    failed: bool,
) -> Result<i32> {
    let subject = target.subject;
    match subject.run.clone() {
        Some(run) => {
            let acting = {
                let run = run.clone();
                in_context(move |target| ci::act_on_run(target, run.clone(), action, failed))
            };
            let target = subject_target(ctx, &subject, Some(&run), &acting).await?;
            act_on_run(ctx, target, run, action, failed).await
        }
        None => {
            let pr = ui::named_item(ctx, subject.pr.clone()).await?;
            let checks = target.checks;
            let acting = {
                let (pr, checks) = (pr.clone(), checks.clone());
                in_context(move |target| {
                    ci::act_on_checks(target, pr.clone(), action, checks.clone())
                })
            };
            let subject_target = subject_target(ctx, &subject, pr.as_ref(), &acting).await?;
            act_on_checks(ctx, subject_target, pr, action, checks).await
        }
    }
}

pub(super) async fn approve(ctx: &CommandContext<CiApproveArgs>, subject: Subject) -> Result<i32> {
    let pr = ui::named_item(ctx, subject.pr.clone()).await?;
    let runs = match subject.run.clone() {
        Some(run) => ApprovedRuns::Run(run),
        None => ApprovedRuns::Pr(pr),
    };
    let approving = {
        let runs = runs.clone();
        in_context(move |target| ci::approve(target, runs.clone()))
    };
    let target = subject_target(ctx, &subject, runs.item(), &approving).await?;
    let approved = ci::approve(target, runs).send(&ctx.paths).await?;
    ctx.emit(&approved_text(&approved), approved)?;
    Ok(0)
}

async fn subject_target(
    ctx: &Context,
    subject: &Subject,
    item: Option<&ItemInput>,
    acting: &Acting,
) -> Result<RepoTarget> {
    let space = ui::maybe_space_of(ctx, subject.space.clone()).await?;
    let repo = subject.repo.name.clone();
    select_item_target(ctx, space, repo, item, acting).await
}

fn approved_text(approved: &RunsApproved) -> String {
    approved
        .approved
        .iter()
        .map(|url| format!("Approved: {url}"))
        .collect::<Vec<_>>()
        .join("\n")
}

async fn act_on_run<C: Prints<RunActed>>(
    ctx: &CommandContext<C>,
    target: RepoTarget,
    run: ItemInput,
    action: CiAction,
    failed: bool,
) -> Result<i32> {
    let acted = (ci::act_on_run(target, run, action, failed))
        .send(&ctx.paths)
        .await?;
    ctx.emit(&run_acted_text(&acted), acted)?;
    Ok(0)
}

fn run_acted_text(acted: &RunActed) -> String {
    match acted.jobs.as_slice() {
        [] => format!("{}: {}", outcome(acted.action), acted.url),
        jobs => format!(
            "{} for {}: {}",
            outcome(acted.action),
            jobs.join(", "),
            acted.url
        ),
    }
}

async fn act_on_checks<C: Prints<CiActed>>(
    ctx: &CommandContext<C>,
    target: RepoTarget,
    item: Option<ItemInput>,
    action: CiAction,
    checks: Vec<String>,
) -> Result<i32> {
    let acted = (ci::act_on_checks(target, item, action, checks))
        .send(&ctx.paths)
        .await?;
    ctx.emit(
        &format!(
            "{} for {}: {}",
            outcome(action),
            acted.checks.join(", "),
            acted.url
        ),
        acted,
    )?;
    Ok(0)
}

fn outcome(action: CiAction) -> &'static str {
    match action {
        CiAction::Rerun => "Rerun started",
        CiAction::Cancel => "Cancelled",
    }
}

/// `ci ls` lists only the repository of the workspace or checkout, while a
/// workflow's URL may name another, and only a workspace links runs.
fn follow_hint(context: Option<&ItemContext>, by_url: bool) -> &'static str {
    match (context, by_url) {
        (
            Some(ItemContext::Space {
                repository: None, ..
            }),
            true,
        ) => "find it in the forge's web UI and follow it with shoal link <URL> opened",
        (
            Some(ItemContext::Space {
                repository: None, ..
            }),
            false,
        ) => "find it with shoal ci ls and follow it with shoal link <URL> opened",
        (Some(_), false) => "find it with shoal ci ls",
        (None, _) | (Some(_), true) => "find it in the forge's web UI",
    }
}

fn started_text(started: &StartedRun, follow: &str) -> String {
    let run = match &started.workflow {
        Some(workflow) => format!("{workflow} on {}", started.branch),
        None => started.branch.clone(),
    };
    match &started.url {
        Some(url) if started.linked => format!(
            "Run started for {run}: {url}\nLinked as opened. Use shoal watch to wait for the result."
        ),
        Some(url) => format!("Run started for {run}: {url}"),
        None => format!("Run started for {run}; {follow}"),
    }
}

#[cfg(test)]
mod tests;
