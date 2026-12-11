use quay_core::views::{
    status::Status,
    thread::{Header, PlanCard, PlanStep, StepState},
};
use ratatui::{
    style::Style,
    text::{Line, Span},
};

use crate::ui::{Tick, text, theme};

/// The most steps an open plan shows.
const OPEN_STEPS: usize = 12;

/// What the thread's agent does now: its status, the progress line it set
/// and its plan, as its current step or, when `plan_open`, every step.
pub fn lines(
    header: &Header,
    plan: Option<&PlanCard>,
    plan_open: bool,
    frame: Tick,
    columns: usize,
) -> Vec<Line<'static>> {
    let mut lines = vec![status_line(header, frame, columns)];
    if let Some(plan) = plan {
        let steps = match plan_open {
            true => open_steps(plan, columns),
            false => current_step(plan, columns).into_iter().collect(),
        };
        lines.extend(branch(steps));
        let blockers = (plan.blockers.iter()).map(|blocker| blocked(blocker, columns));
        lines.extend(branch(blockers.collect()));
    }
    lines
}

fn status_line(header: &Header, frame: Tick, columns: usize) -> Line<'static> {
    let tone = theme::tone(header.status.tone());
    let mark = match header.status {
        Status::Working => frame.spinner(),
        status => glyph(status),
    };
    let mut spans = vec![
        Span::styled(mark, tone),
        Span::raw(" "),
        Span::styled(header.status.label(), theme::bold()),
    ];
    if let Some(progress) = &header.progress {
        let room = columns.saturating_sub(text::width(&spans) + 3);
        spans.push(Span::styled(
            format!(" · {}", text::truncate(progress, room)),
            theme::dim(),
        ));
    }
    Line::from(spans)
}

/// The mark of a status, alike in the sidebar and the thread.
pub fn glyph(status: Status) -> &'static str {
    match status {
        Status::PendingApproval => "!",
        Status::AwaitingInput => "?",
        Status::Failed => "✗",
        Status::Blocked => "⊘",
        Status::Working => "●",
        Status::Queued => "◌",
        Status::ReadyForReview => "◆",
        Status::Done => "✔",
        Status::Stopped => "■",
        Status::Idle => "○",
    }
}

/// The step under way, else the first one left, with how far the plan is.
fn current_step(plan: &PlanCard, columns: usize) -> Option<Line<'static>> {
    let step = (plan.steps.iter())
        .find(|step| step.state == StepState::Current)
        .or_else(|| plan.steps.iter().find(|step| step.state != StepState::Done))?;
    let summary = format!(" · {}", plan.summary);
    let room = columns.saturating_sub(BRANCH_WIDTH + summary.len());
    let mut line = step_line(step, room);
    line.push_span(Span::styled(summary, theme::dim()));
    Some(line)
}

fn open_steps(plan: &PlanCard, columns: usize) -> Vec<Line<'static>> {
    let room = columns.saturating_sub(BRANCH_WIDTH);
    let mut lines: Vec<_> = (plan.steps.iter().take(OPEN_STEPS))
        .flat_map(|step| {
            let blockers = (step.blockers.iter()).map(move |blocker| blocked(blocker, room));
            std::iter::once(step_line(step, room)).chain(blockers)
        })
        .collect();
    if plan.steps.len() > OPEN_STEPS {
        let more = format!("… +{} steps", plan.steps.len() - OPEN_STEPS);
        lines.push(Line::styled(more, theme::dim()));
    }
    lines
}

fn step_line(step: &PlanStep, columns: usize) -> Line<'static> {
    let (mark, style) = match step.state {
        StepState::Done => ("✔ ", theme::dim()),
        StepState::Current => ("□ ", theme::bold()),
        StepState::Blocked => ("⊘ ", theme::tone(quay_core::views::status::Tone::Danger)),
        StepState::Pending => ("□ ", Style::new()),
    };
    let name = text::truncate(&step.name, columns.saturating_sub(2));
    Line::from(vec![Span::styled(mark, style), Span::styled(name, style)])
}

fn blocked(blocker: &str, columns: usize) -> Line<'static> {
    let blocker = text::truncate(blocker, columns.saturating_sub(BRANCH_WIDTH + 11));
    Line::styled(
        format!("Blocked by {blocker}"),
        theme::tone(quay_core::views::status::Tone::Danger),
    )
}

const BRANCH_WIDTH: usize = 4;

/// `lines` under the line above them, after `└`.
pub fn branch(lines: Vec<Line<'static>>) -> Vec<Line<'static>> {
    (lines.into_iter().enumerate())
        .map(|(index, line)| {
            let lead = if index == 0 { "  └ " } else { "    " };
            let mut spans = vec![Span::styled(lead, theme::dim())];
            // The lead keeps its own style, so the line's goes to its spans.
            spans.extend((line.spans.into_iter()).map(|span| {
                let style = line.style.patch(span.style);
                span.style(style)
            }));
            Line::from(spans)
        })
        .collect()
}
