//! An approval request as lines: what approving it does, who asks and
//! why, then its options.
use quay_core::views::{Role, status::Tone, thread::ApprovalCard};
use ratatui::text::{Line, Span};

use super::timeline::PROMPT;
use crate::{
    markdown,
    ui::{Palette, markdown as rendered, text, theme},
};

/// The most lines of a request's description above its options.
const DESCRIPTION_ROWS: usize = 12;
const INDENT: &str = "  ";

/// The lines of `card` at `columns`, with the option at `choice` marked.
pub fn lines(
    card: &ApprovalCard,
    choice: usize,
    palette: Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let mut lines = heading(card, columns);
    let description = description(card, palette, columns);
    if !description.is_empty() {
        lines.push(Line::default());
        lines.extend(shortened(description));
    }
    lines.push(Line::default());
    match decision_state(card) {
        Some(state) => lines.push(Line::styled(format!("{INDENT}{state}"), theme::dim())),
        None => lines.extend(options(card, choice)),
    }
    lines
}

/// What approving `card` does, then who asks.
fn heading(card: &ApprovalCard, columns: usize) -> Vec<Line<'static>> {
    let room = columns.saturating_sub(INDENT.len());
    let title = Line::from(vec![
        Span::raw(INDENT),
        Span::styled(text::truncate(&card.title, room), theme::bold()),
    ]);
    let asker = format!("{INDENT}{} asks · {}", card.space, card.number);
    vec![title, Line::styled(asker, theme::dim())]
}

/// Why `card`'s space asks, what it proposes and what the proposal lacks.
fn description(card: &ApprovalCard, palette: Palette, columns: usize) -> Vec<Line<'static>> {
    let mut description = Vec::new();
    if !card.reason.trim().is_empty() {
        let reason = [Span::raw(format!("Reason: {}", card.reason)).style(theme::italic())];
        description.extend(text::wrap(&reason, columns, &indent(), &indent()));
    }
    if let Some(body) = &card.body {
        description.extend(rendered::markdown(
            &markdown::parse(body),
            palette,
            columns,
            &indent(),
        ));
    }
    for warning in &card.warnings {
        let warning = [Span::styled(
            format!("⚠ {warning}"),
            theme::tone(Tone::Attention),
        )];
        description.extend(text::wrap(&warning, columns, &indent(), &indent()));
    }
    description
}

/// `description` cut to what leaves the options on screen, with how many
/// lines it hides.
fn shortened(mut description: Vec<Line<'static>>) -> Vec<Line<'static>> {
    let hidden = description.len().saturating_sub(DESCRIPTION_ROWS);
    description.truncate(DESCRIPTION_ROWS);
    if hidden > 0 {
        description.push(Line::styled(
            format!("{INDENT}… +{hidden} lines"),
            theme::dim(),
        ));
    }
    description
}

/// What the daemon does about a request the user decided.
fn decision_state(card: &ApprovalCard) -> Option<&'static str> {
    match (card.deciding, card.running) {
        (Some(true), _) => Some("Approving…"),
        (Some(false), _) => Some("Denying…"),
        (None, true) => Some("Approved; running…"),
        (None, false) => None,
    }
}

/// The options of `card`, each with the key that chooses it, the one at
/// `choice` marked.
fn options(card: &ApprovalCard, choice: usize) -> Vec<Line<'static>> {
    let marked = choice.min(card.actions.len().saturating_sub(1));
    let option = |(index, action): (usize, &quay_core::views::Action)| {
        let key = match action.role {
            Role::Destructive => "n",
            _ => "y",
        };
        let option = format!("{}. {} ({key})", index + 1, action.label);
        match index == marked {
            true => Line::styled(
                format!("{PROMPT}{option}"),
                theme::accent().patch(theme::bold()),
            ),
            false => Line::raw(format!("{INDENT}{option}")),
        }
    };
    card.actions.iter().enumerate().map(option).collect()
}

fn indent() -> [Span<'static>; 1] {
    [Span::raw(INDENT)]
}

#[cfg(test)]
mod tests;
