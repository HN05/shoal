use quay_core::views::thread::{Header, Toolbar};
use ratatui::text::{Line, Span};

use crate::ui::{text, theme};

/// The thread's first line: what it is, by its title and number.
pub fn title(header: &Header, columns: usize) -> Line<'static> {
    let number = format!(" {}", header.number);
    let room = columns.saturating_sub(text::width(&[Span::raw(number.clone())]));
    let mut title = Span::styled(text::truncate(&header.title, room), theme::bold());
    if header.renaming {
        title = title.style(theme::dim());
    }
    Line::from(vec![title, Span::styled(number, theme::dim())])
}

/// The branch of the thread's worktree, with the workspace it builds on.
pub fn branch(toolbar: &Toolbar) -> Option<String> {
    toolbar.branch.as_ref().map(|branch| match &toolbar.base {
        Some(base) => format!("{branch} ← {base}"),
        None => branch.clone(),
    })
}
