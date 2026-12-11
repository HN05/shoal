use quay_core::views::{
    status::Tone,
    thread::{Detail, DetailTone, StepState, Work, WorkState},
};
use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};

use super::{BULLET, HANGING};
use crate::ui::{Tick, text, theme, thread::status::branch};

/// The most lines a work item's subject takes, such as a long command.
const SUBJECT_ROWS: usize = 2;
/// How wide the `└` that starts an item's details is, with its indent.
const BRANCH_WIDTH: usize = 4;

/// A work item's lines: what the agent did, then its details under `└`.
pub fn lines(work: &Work, frame: Tick, columns: usize) -> Vec<Line<'static>> {
    let bullet = match work.state {
        WorkState::Running => Span::styled(format!("{} ", frame.spinner()), theme::accent()),
        WorkState::Done => Span::styled(BULLET, Style::new().fg(Color::Green)),
        WorkState::Failed => Span::styled(BULLET, theme::tone(Tone::Danger)),
    };
    let mut said = vec![Span::styled(work.verb.clone(), theme::bold())];
    if !work.subject.is_empty() {
        said.push(Span::raw(format!(" {}", one_line(&work.subject))));
    }
    let mut lines = text::wrap(&said, columns, &[bullet], &[Span::raw(HANGING)]);
    if lines.len() > SUBJECT_ROWS {
        lines.truncate(SUBJECT_ROWS);
        if let Some(last) = lines.last_mut() {
            last.push_span(Span::styled(" …", theme::dim()));
        }
    }
    let room = columns.saturating_sub(BRANCH_WIDTH);
    let details = work.details.iter().map(|detail| detail_line(detail, room));
    lines.extend(branch(details.collect()));
    lines
}

/// `text` on one line, its line breaks shown as `⏎`.
fn one_line(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join(" ⏎ ")
}

fn detail_line(detail: &Detail, columns: usize) -> Line<'static> {
    let (mark, style) = match detail.tone {
        DetailTone::Plain => ("", Style::new()),
        DetailTone::Muted => ("", theme::dim()),
        DetailTone::Added => ("+ ", Style::new().fg(Color::Green)),
        DetailTone::Removed => ("- ", Style::new().fg(Color::Red)),
        DetailTone::Step(StepState::Done) => ("✔ ", theme::dim()),
        DetailTone::Step(StepState::Current) => ("□ ", theme::bold()),
        DetailTone::Step(StepState::Blocked) => ("⊘ ", theme::tone(Tone::Danger)),
        DetailTone::Step(StepState::Pending) => ("□ ", Style::new()),
    };
    let shown = text::truncate(
        &detail.text.replace('\t', "    "),
        columns.saturating_sub(mark.chars().count()),
    );
    Line::styled(format!("{mark}{shown}"), style)
}

#[cfg(test)]
mod tests;
