use quay_core::views::status::Tone;
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

/// What marks the prompt, the selection and the keys of a hint.
pub const ACCENT: Color = Color::Cyan;

/// Secondary text, in the terminal's own dim rather than a gray that a
/// theme may hide.
pub fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn accent() -> Style {
    Style::new().fg(ACCENT)
}

pub fn tone(tone: Tone) -> Style {
    match tone {
        Tone::Attention => Style::new().fg(Color::Yellow),
        Tone::Active => Style::new().fg(ACCENT),
        Tone::Success => Style::new().fg(Color::Green),
        Tone::Danger => Style::new().fg(Color::Red),
        Tone::Muted => dim(),
    }
}

pub fn italic() -> Style {
    Style::new().add_modifier(Modifier::ITALIC)
}

pub fn reversed() -> Style {
    Style::new().add_modifier(Modifier::REVERSED)
}

pub fn tone_danger() -> Style {
    tone(Tone::Danger).add_modifier(Modifier::BOLD)
}

/// The colours the client makes from the terminal's own. A terminal that
/// did not tell its background gets none, and shows no fills.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Palette {
    /// What fills a block: what the user writes, and a selection.
    pub band: Option<Color>,
    /// What fills a panel beside the main view.
    pub panel: Option<Color>,
    /// What fills what lies over the view, and the row the cursor is on in
    /// a panel.
    pub raised: Option<Color>,
    /// What fills the row the cursor is on in what is raised.
    pub highlight: Option<Color>,
}

/// How far a block's content stands from its left edge, after its bar.
pub const BLOCK_INDENT: usize = 2;
/// How many lines a block adds above its content.
pub const BLOCK_EDGE: usize = 1;

impl Palette {
    /// The palette over a terminal with `background`: fills a little
    /// lighter than a dark background, and a little darker than a light one.
    pub fn over(background: Option<(u8, u8, u8)>) -> Self {
        let Some((red, green, blue)) = background else {
            return Self::default();
        };
        let light = u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114 > 128_000;
        // Darkening a light background shows more than lightening a dark one.
        let (toward, strength) = if light { (0.0, 0.6) } else { (255.0, 1.0) };
        let blend = |share: f32| {
            let share = share * strength;
            let part = |part: u8| (f32::from(part) * (1.0 - share) + toward * share) as u8;
            Some(Color::Rgb(part(red), part(green), part(blue)))
        };
        Self {
            band: blend(0.10),
            panel: blend(0.04),
            raised: blend(0.16),
            highlight: blend(0.28),
        }
    }

    /// `lines` as a block `columns` wide: after a bar at its left, on the
    /// band, with an empty line of it above and below.
    pub fn block(&self, lines: Vec<Line<'static>>, columns: usize) -> Vec<Line<'static>> {
        let fill = self
            .band
            .map_or_else(Style::new, |band| Style::new().bg(band));
        let row = |line: Line<'static>| {
            let room = columns.saturating_sub(BLOCK_INDENT + line.width());
            let mut spans = vec![
                Span::styled("▌", accent().patch(fill)),
                Span::styled(" ", fill),
            ];
            spans.extend(line.spans.into_iter().map(|span| {
                let style = fill.patch(line.style).patch(span.style);
                span.style(style)
            }));
            spans.push(Span::styled(" ".repeat(room), fill));
            Line::from(spans)
        };
        std::iter::once(Line::default())
            .chain(lines)
            .chain(std::iter::once(Line::default()))
            .map(row)
            .collect()
    }

    /// The style of what is selected among its like: on the band, or
    /// reversed where the terminal gives none.
    pub fn selected(&self) -> Style {
        match self.band {
            Some(band) => Style::new().bg(band).add_modifier(Modifier::BOLD),
            None => reversed().patch(bold()),
        }
    }
}

#[cfg(test)]
mod tests;
