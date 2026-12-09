//! `shoal approvals`: listing, deciding, escalating and withdrawing approval
//! requests.
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;

mod picker;

pub(super) use picker::{decide_row, print_rows};

use super::EXIT_BUSY;
use crate::client::{leases::RefusalCode, output::acquisition::NotAcquired};
use crate::{
    cli::{
        args::approvals::{ApprovalsArgs, WithdrawArgs},
        context::{CommandContext, Context},
        leaf::{LeafCommand, Prints},
        output::{Palette, Style},
        ui::{self, Cell},
    },
    client::{approvals, output::approvals::Approvals},
};
use shoal_protocol::protocol::operations::OperationRef;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    approvals::{
        ApprovalNumber, ApprovalRequest, DecisionStatus, Duplicate, GateStep, ProposalDecision,
        Specification,
    },
    item_numbers::ItemNumber,
};

impl LeafCommand for ApprovalsArgs {
    const PATH: &'static [&'static str] = &["approvals"];
    type Output = Approvals;
}

impl LeafCommand for WithdrawArgs {
    const PATH: &'static [&'static str] = &["approvals", "withdraw"];
    type Output = ApprovalRequest;
}

pub(super) async fn run(ctx: &CommandContext<ApprovalsArgs>, args: ApprovalsArgs) -> Result<i32> {
    let details = decision_details(&args)?;
    if args.approve || args.deny {
        return decide(ctx, args.number, args.approve, details).await;
    }
    ensure!(
        details == ProposalDecision::default(),
        "use --approve with a title or body"
    );
    match args.number {
        Some(number) if args.escalate => escalate(ctx, number, None).await,
        Some(number) if args.withdraw => withdraw(ctx, number).await,
        Some(number) => show(ctx, number).await,
        None => list(ctx, ui::given_space(ctx, args.space, args.by_item).await?).await,
    }
}

fn decision_details(args: &ApprovalsArgs) -> Result<ProposalDecision> {
    Ok(ProposalDecision {
        title: args.title.clone(),
        body: super::items::read_body(crate::cli::args::BodyArgs {
            body: args.body.body.clone(),
            body_file: args.body.body_file.clone(),
        })?,
        reason: args.reason.clone(),
        duplicate_of: match (&args.duplicate_of, args.duplicate_of_approval) {
            (Some(issue), _) => Some(Duplicate::Issue(issue.clone())),
            // Another space's proposal, which no bare number names.
            (None, Some(approval)) => Some(Duplicate::Approval(approval.resolve(None)?)),
            (None, None) => None,
        },
    })
}

async fn show(ctx: &CommandContext<ApprovalsArgs>, number: ApprovalNumber) -> Result<i32> {
    show_request(ctx, numbered(ctx, number).await?).await
}

async fn numbered(ctx: &Context, number: ApprovalNumber) -> Result<Box<ApprovalRequest>> {
    approvals::show(&ctx.paths, number).await
}

async fn show_request(
    ctx: &CommandContext<ApprovalsArgs>,
    request: Box<ApprovalRequest>,
) -> Result<i32> {
    if ctx.interactive_output() && request.status == DecisionStatus::Pending {
        if let Some(decided) = prompt_decision(ctx, request).await? {
            ctx.emit(&decided_message(&decided), *decided)?;
        }
        return Ok(0);
    }
    ctx.show(*request, |request| print_details(ctx, request))?;
    Ok(0)
}

/// Ask whether to approve `request` and submit the answer, returning the
/// decided request; `None` when this process does not decide it.
async fn prompt_decision(
    ctx: &Context,
    request: Box<ApprovalRequest>,
) -> Result<Option<Box<ApprovalRequest>>> {
    ensure_scope_token(ctx)?;
    print_details(ctx, &request);
    if !can_decide(ctx, &request).await? {
        return Ok(None);
    }
    let approve = prompt_decision_answer(ctx)?;
    let decided = submit(
        ctx,
        request.number.into(),
        approve,
        Some(request),
        ProposalDecision::default(),
    )
    .await?;
    Ok(Some(decided))
}

/// Whether this process decides `request`: the user any, a scoped process
/// one routed to its space, or one of another space as its `decide`
/// permission allows, which the daemon confines to the spaces below.
async fn can_decide(ctx: &Context, request: &ApprovalRequest) -> Result<bool> {
    if !ctx.inherits_scope() {
        return Ok(true);
    }
    let owner = match crate::env::own_space(&ctx.env) {
        Some(own) => own,
        None => {
            let owner = ui::select_workspace(ctx, None, ui::Fallback::OwnSpace).await?;
            crate::client::workspaces::inspect(owner.clone())
                .send(&ctx.paths)
                .await?
                .workspace
                .id
        }
    };
    let decide = crate::config::permissions::PermissionKey::Decide;
    Ok(request.decider.as_ref() == Some(&owner)
        || (request.space_id != owner
            && crate::cli::commands::authorization::permits(ctx, decide).await?))
}

/// Read `y` or `n`; anything else leaves the request undecided.
fn prompt_decision_answer(ctx: &Context) -> Result<bool> {
    let answer = ui::input_or_cancel(ctx, "Approve? [y/n]")?.unwrap_or_default();
    match answer.trim().to_ascii_lowercase().as_str() {
        "y" => Ok(true),
        "n" => Ok(false),
        _ => Err(ui::SelectionCanceled.into()),
    }
}

fn print_request(request: &ApprovalRequest) {
    outln!("{}", describe(request));
    for line in details(request) {
        outln!("  {line}");
    }
}

fn print_details(ctx: &Context, request: &ApprovalRequest) {
    let palette = Palette::stdout(ctx.json);
    let heading = format!(
        "Approval {}: {}",
        request.number.approval(),
        request.subject()
    );
    outln!("{}", palette.paint(Style::Heading, heading));
    for line in ui::aligned(detail_rows(request), palette) {
        outln!("  {line}");
    }
    if let Some(body) = proposed_body(request).filter(|body| !body.trim().is_empty()) {
        outln!();
        for line in body.lines() {
            outln!("  {line}");
        }
    }
}

/// What the gate did with the request: deciding it, allowing it, or the
/// reason and case it passed it on for.
fn gate_step(request: &ApprovalRequest) -> String {
    match &request.gate {
        None => String::new(),
        Some(GateStep::Deciding) => "deciding".into(),
        Some(GateStep::Allowed) => "allowed".into(),
        Some(GateStep::Unapplied { error }) => format!("allowed, then failed: {error}"),
        Some(GateStep::Unjudged { reason }) => format!("not judged: {reason}"),
        Some(GateStep::Escalated { reason, rule }) => format!("passed on: {reason} (case: {rule})"),
    }
}

fn detail_rows(request: &ApprovalRequest) -> Vec<[Cell; 2]> {
    let mut rows = Vec::new();
    let mut row = |label: &str, value: String| {
        if !value.is_empty() {
            rows.push([(label.to_owned(), Some(Style::Muted)), (value, None)]);
        }
    };
    if request.status != DecisionStatus::Pending {
        row("Status", request.status.to_string());
    }
    row("Space", space_label(request));
    row("Reason", request.reason.clone());
    row("Gate", gate_step(request));
    match proposed_labels(request) {
        Some(labels) => row("Labels", labels.join(", ")),
        None => row("Settings", settings(&request.specification)),
    }
    row(
        "URL",
        (request.url.as_ref()).map_or_else(String::new, ToString::to_string),
    );
    rows
}

fn proposed_labels(request: &ApprovalRequest) -> Option<&Vec<String>> {
    request
        .proposed_issue()
        .map(|proposed| &proposed.issue.labels)
        .or_else(|| {
            request
                .proposed_pull()
                .map(|proposed| &proposed.pull.labels)
        })
}

fn proposed_body(request: &ApprovalRequest) -> Option<&str> {
    request
        .proposed_issue()
        .map(|proposed| proposed.issue.body.as_str())
        .or_else(|| {
            request
                .proposed_pull()
                .map(|proposed| proposed.pull.body.as_str())
        })
}

/// The settings an approval grants as `key=value` pairs; nested settings
/// take dotted keys and unset ones are left out.
fn settings(specification: &Specification) -> String {
    fn flatten(key: &str, value: &Value, pairs: &mut Vec<String>) {
        match value {
            Value::Null => {}
            Value::Object(fields) => {
                for (field, value) in fields {
                    let nested = match key {
                        "" => field.clone(),
                        _ => format!("{key}.{field}"),
                    };
                    flatten(&nested, value, pairs);
                }
            }
            Value::String(text) => pairs.push(format!("{key}={text}")),
            value => pairs.push(format!("{key}={value}")),
        }
    }
    let mut pairs = Vec::new();
    if let Ok(value) = serde_json::to_value(specification) {
        flatten("", &value, &mut pairs);
    }
    pairs.join("  ")
}

/// Approve or deny a request, choosing among pending ones when no number is
/// given. Only proposals take `details`.
async fn decide(
    ctx: &CommandContext<ApprovalsArgs>,
    number: Option<ApprovalNumber>,
    approve: bool,
    details: ProposalDecision,
) -> Result<i32> {
    ensure_scope_token(ctx)?;
    // Refused before the picker asks which request.
    details.check(approve)?;
    let (number, shown) = match number {
        Some(number) => (number, None),
        // Workspace processes decide only the requests routed to them, by number.
        None if ctx.inherits_scope() => {
            anyhow::bail!("workspace processes decide by number: shoal approvals s3/ap2 --approve")
        }
        None => {
            let picked = picker::pick_pending(ctx).await?;
            (picked.number.into(), Some(Box::new(picked)))
        }
    };
    let decided = submit(ctx, number, approve, shown, details).await?;
    ctx.emit(&decided_message(&decided), *decided)?;
    Ok(0)
}

/// Approve or deny the pending request `number` created at `created_at`,
/// as a list showed it: refuse one that replaced it, and ask which with
/// what it grants in view.
pub(super) async fn decide_listed<C: Prints<ApprovalRequest>>(
    ctx: &CommandContext<C>,
    number: ItemNumber,
    created_at: crate::time::UnixTime,
) -> Result<i32> {
    ensure_scope_token(ctx)?;
    let request = list_requests(ctx, None)
        .await?
        .into_iter()
        .find(|request| {
            request.number == number
                && request.created_at == created_at
                && request.status == DecisionStatus::Pending
        })
        .with_context(|| {
            format!(
                "approval request {number} changed since it was listed",
                number = number.approval()
            )
        })?;
    if let Some(decided) = prompt_decision(ctx, Box::new(request)).await? {
        ctx.emit(&decided_message(&decided), *decided)?;
    }
    Ok(0)
}

/// Send the decision on request `number`, which `shown` names when the
/// user chose it from a list, so a request reusing its number is refused,
/// and return the decided request. Only proposals take `details`.
async fn submit(
    ctx: &Context,
    number: ApprovalNumber,
    approve: bool,
    shown: Option<Box<ApprovalRequest>>,
    details: ProposalDecision,
) -> Result<Box<ApprovalRequest>> {
    let env = crate::env::without_secrets(&ctx.env);
    let mut request = approvals::decide(&ctx.paths, number, approve, shown, details, env).await?;
    // An approved push runs in an operation whose end decides the request,
    // on the machine of the space that asked.
    if let Some(operation) = request.operation.clone()
        && request.status == DecisionStatus::Pending
    {
        let space = SpaceSelector::id(&request.space_id);
        let operation = OperationRef::in_space(operation, space);
        request = super::operations::follow_started(ctx, operation).await?;
    }
    for warning in &request.warnings {
        eprintln!("{warning}");
    }
    Ok(request)
}

/// What a decision on `request` prints: its outcome and the item it opened.
fn decided_message(request: &ApprovalRequest) -> String {
    match &request.url {
        Some(url) => format!("{}\n  {url}", outcome(request)),
        None => outcome(request),
    }
}

async fn escalate(
    ctx: &CommandContext<ApprovalsArgs>,
    number: ApprovalNumber,
    shown: Option<Box<ApprovalRequest>>,
) -> Result<i32> {
    ensure_scope_token(ctx)?;
    let space = ui::select_space(ctx, None, ui::Fallback::OwnSpace).await?;
    let request = approvals::escalate(&ctx.paths, space.clone(), number, shown).await?;
    let decider = match &request.decider {
        Some(_) => "the space above",
        None => "the user",
    };
    ctx.emit(
        &format!("Passed approval {} to {decider}", request.number.approval()),
        *request,
    )?;
    Ok(0)
}

/// A process that cleared the scope token it inherits would act as the user.
pub(super) fn ensure_scope_token(ctx: &Context) -> Result<()> {
    ensure!(
        ctx.paths.is_scoped() || !ctx.inherits_scope(),
        "workspace processes cannot decide approval requests without their scope token"
    );
    Ok(())
}

pub(super) async fn withdraw<C: Prints<ApprovalRequest>>(
    ctx: &CommandContext<C>,
    number: ApprovalNumber,
) -> Result<i32> {
    let space = numbered(ctx, number).await?.space_id;
    let request = approvals::withdraw(&ctx.paths, SpaceSelector::id(&space), number).await?;
    ctx.emit(&outcome(&request), *request)?;
    Ok(0)
}

async fn list(ctx: &CommandContext<ApprovalsArgs>, space: Option<SpaceSelector>) -> Result<i32> {
    let requests = list_requests(ctx, space.clone()).await?;
    if ctx.interactive_output() && !requests.is_empty() {
        return picker::pick_and_open(ctx, space, requests).await;
    }
    ctx.show(requests, |requests| {
        for request in requests {
            print_request(request);
        }
        if requests.is_empty() {
            outln!("No approval requests");
        }
    })?;
    Ok(0)
}

pub(super) async fn list_requests(
    ctx: &Context,
    space: Option<SpaceSelector>,
) -> Result<Vec<ApprovalRequest>> {
    approvals::list(&ctx.paths, space).await
}

pub(in crate::cli) fn about(request: &ApprovalRequest) -> String {
    match request.reason.as_str() {
        "" => request.subject(),
        reason => format!("{}: {reason}", request.subject()),
    }
}

fn outcome(request: &ApprovalRequest) -> String {
    format!(
        "Approval {} {}: {}",
        request.number.approval(),
        request.status,
        request.subject()
    )
}

/// One line with what the user needs to decide a request: the description
/// and the exact settings an approval grants, or what a proposal opens.
pub(in crate::cli) fn summary(request: &ApprovalRequest) -> String {
    if request.target.is_proposal() {
        return describe(request);
    }
    format!(
        "{}  {}",
        describe(request),
        settings(&request.specification)
    )
}

fn describe(request: &ApprovalRequest) -> String {
    let reason = match request.reason.as_str() {
        "" => String::new(),
        reason => format!(": {reason}"),
    };
    format!(
        "{} [{}] {} in space {}{reason}",
        request.number.approval(),
        request.status,
        request.subject(),
        space_label(request),
    )
}

pub(in crate::cli) fn space_label(request: &ApprovalRequest) -> String {
    match request.space_removed {
        true => format!("{} (removed)", request.space_name()),
        false => request.space_name().to_owned(),
    }
}

/// The lines below a request in a listing: a proposal's labels and
/// description, which the user may edit before approving, or the exact
/// settings an approval grants.
fn details(request: &ApprovalRequest) -> Vec<String> {
    let (labels, body) = if let Some(proposed) = request.proposed_issue() {
        (&proposed.issue.labels, &proposed.issue.body)
    } else if let Some(proposed) = request.proposed_pull() {
        (&proposed.pull.labels, &proposed.pull.body)
    } else {
        return vec![settings(&request.specification)];
    };
    let mut lines = Vec::new();
    if !labels.is_empty() {
        lines.push(format!("Labels: {}", labels.join(", ")));
    }
    lines.extend(body.lines().map(|line| format!("  {line}")));
    lines
}

pub(super) fn declined(ctx: &Context, request: &ApprovalRequest) -> Result<i32> {
    ctx.approval(
        &describe(request),
        NotAcquired {
            acquired: false,
            code: Some(RefusalCode::approval(request)),
            message: None,
            pool: None,
            resource: None,
            request: Some(Box::new(request.clone())),
        },
    )?;
    Ok(EXIT_BUSY)
}
