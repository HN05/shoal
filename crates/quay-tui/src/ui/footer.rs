use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr as _;

use super::{Palette, text, theme};

/// The chip of the mode in which keys move about and act.
pub fn normal(palette: Palette) -> Span<'static> {
    Span::styled(" NORMAL ", palette.selected())
}

/// The chip of the mode in which keys type.
pub fn insert() -> Span<'static> {
    Span::styled(" INSERT ", theme::accent().patch(theme::reversed()))
}

/// A view's last line: the `mode` the keys are in, the keys that act
/// here, each before what it does, and `place` at the right where it fits
/// beside them.
pub fn line(
    mode: Span<'static>,
    hints: &[(&str, &str)],
    place: &str,
    columns: usize,
) -> Line<'static> {
    let mut spans = vec![mode, Span::raw("  ")];
    for (key, does) in hints {
        spans.push(Span::raw((*key).to_owned()));
        spans.push(Span::styled(format!(" {does}   "), theme::dim()));
    }
    let used = text::width(&spans);
    let gap = columns.saturating_sub(used + place.width());
    if gap >= 1 {
        spans.push(Span::styled(
            format!("{}{place}", " ".repeat(gap)),
            theme::dim(),
        ));
    }
    Line::from(spans)
}
