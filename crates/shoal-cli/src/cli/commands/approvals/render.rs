use serde_json::Value;
use shoal_protocol::approvals::{
    ApprovalRequest, DecisionStatus, GateStep, LabelSpecification, ProposedLabelChange,
    Specification,
};

use crate::cli::{
    context::Context,
    output::{Palette, Style},
    ui::{self, Cell},
};

pub(super) fn print_request(request: &ApprovalRequest) {
    outln!("{}", describe(request));
    for line in details(request) {
        outln!("  {line}");
    }
}

pub(super) fn print_details(ctx: &Context, request: &ApprovalRequest) {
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
    if let Some(body) = shown_body(&request.specification).filter(|body| !body.trim().is_empty()) {
        outln!();
        for line in body.lines() {
            outln!("  {line}");
        }
    }
}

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
    if let Some(proposed) = request.proposed_label() {
        for (label, value) in label_rows(proposed) {
            row(label, value);
        }
    } else {
        match proposed_labels(request) {
            Some(labels) => row("Labels", labels.join(", ")),
            None => row("Settings", settings(&request.specification)),
        }
    }
    if let Some(blockers) = proposed_blockers(request) {
        row("Blockers", blockers);
    }
    row(
        "URL",
        (request.url.as_ref()).map_or_else(String::new, ToString::to_string),
    );
    rows
}

/// What a proposed label change shows: where, what it changes, the label as
/// it was read and as the change leaves it, or for a deletion, the open
/// issues and PRs that lose it.
fn label_rows(proposed: &LabelSpecification) -> Vec<(&'static str, String)> {
    let mut rows = vec![("Repository", proposed.repository.clone())];
    match &proposed.change {
        ProposedLabelChange::Create(_) => rows.push(("Change", "create".to_owned())),
        ProposedLabelChange::Edit { current, .. } => {
            rows.push(("Change", "edit".to_owned()));
            rows.push(("Current", current.label.described()));
        }
        ProposedLabelChange::Delete(plan) => {
            rows.push(("Change", "delete".to_owned()));
            rows.push(("Current", plan.label.label.described()));
            rows.push(("Open issues", plan.uses.open_issues.to_string()));
            rows.push((
                "Open PRs",
                format!("{}, drafts included", plan.uses.open_prs),
            ));
            rows.push(("Closed items", "lose the label too".to_owned()));
        }
    }
    if let Some(result) = &proposed.result {
        rows.push(("Result", result.described()));
    }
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

fn proposed_blockers(request: &ApprovalRequest) -> Option<String> {
    let blockers = &request.proposed_issue()?.blockers;
    if blockers.is_empty() {
        return None;
    }
    let items = blockers.iter().map(ToString::to_string).collect::<Vec<_>>();
    Some(items.join(", "))
}

/// The text shown below the details: a proposal's body, or what an action
/// shows besides itself, such as a skill's diff.
fn shown_body(specification: &Specification) -> Option<&str> {
    match specification {
        Specification::Issue(proposed) => Some(&proposed.issue.body),
        Specification::Pull(proposed) => Some(&proposed.pull.body),
        Specification::Action(action) => action.detail.as_deref(),
        _ => None,
    }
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
    if let Ok(mut value) = serde_json::to_value(specification) {
        // An action's detail shows below the rows, as a body does.
        if let Some(fields) = value.as_object_mut() {
            fields.remove("detail");
        }
        flatten("", &value, &mut pairs);
    }
    pairs.join("  ")
}

pub(super) fn decided_message(request: &ApprovalRequest) -> String {
    match &request.url {
        Some(url) => format!("{}\n  {url}", outcome(request)),
        None => outcome(request),
    }
}

pub(in crate::cli) fn about(request: &ApprovalRequest) -> String {
    let mut subject = request.subject();
    if let Some(blockers) = proposed_blockers(request) {
        subject.push_str(&format!(" (blocked by {blockers})"));
    }
    match request.reason.as_str() {
        "" => subject,
        reason => format!("{subject}: {reason}"),
    }
}

pub(super) fn outcome(request: &ApprovalRequest) -> String {
    format!(
        "Approval {} {}: {}",
        request.number.approval(),
        request.status,
        request.subject()
    )
}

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

pub(super) fn describe(request: &ApprovalRequest) -> String {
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

fn details(request: &ApprovalRequest) -> Vec<String> {
    if let Some(proposed) = request.proposed_label() {
        let rows = label_rows(proposed).into_iter();
        return rows
            .map(|(label, value)| format!("{label}: {value}"))
            .collect();
    }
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
    if let Some(blockers) = proposed_blockers(request) {
        lines.push(format!("Blockers: {blockers}"));
    }
    lines.extend(body.lines().map(|line| format!("  {line}")));
    lines
}

#[cfg(test)]
mod tests;
