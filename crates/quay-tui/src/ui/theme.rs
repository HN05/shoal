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
    /// What fills a line a diff adds.
    pub added: Option<Color>,
    /// What fills a line a diff removes.
    pub removed: Option<Color>,
}

type Rgb = (u8, u8, u8);

/// How much of a diff's green or red its fills take.
const DIFF_TINT: f32 = 0.16;
const GREEN: Rgb = (64, 190, 96);
const RED: Rgb = (224, 72, 72);
const BLACK: Rgb = (0, 0, 0);
const WHITE: Rgb = (255, 255, 255);

fn is_light((red, green, blue): Rgb) -> bool {
    u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114 > 128_000
}

fn mixed(from: Rgb, toward: Rgb, share: f32) -> Color {
    let part =
        |from: u8, toward: u8| (f32::from(from) * (1.0 - share) + f32::from(toward) * share) as u8;
    Color::Rgb(
        part(from.0, toward.0),
        part(from.1, toward.1),
        part(from.2, toward.2),
    )
}

/// How far a block's content stands from its left edge, after its bar.
pub const BLOCK_INDENT: usize = 2;
/// How many lines a block adds above its content.
pub const BLOCK_EDGE: usize = 1;

impl Palette {
    /// The palette over a terminal with `background`: fills a little
    /// lighter than a dark background, and a little darker than a light one.
    pub fn over(background: Option<Rgb>) -> Self {
        let Some(background) = background else {
            return Self::default();
        };
        // Darkening a light background shows more than lightening a dark one.
        let (toward, strength) = if is_light(background) {
            (BLACK, 0.6)
        } else {
            (WHITE, 1.0)
        };
        let blend = |share: f32| Some(mixed(background, toward, share * strength));
        let tint = |toward: Rgb| Some(mixed(background, toward, DIFF_TINT));
        Self {
            band: blend(0.10),
            panel: blend(0.04),
            raised: blend(0.16),
            highlight: blend(0.28),
            added: tint(GREEN),
            removed: tint(RED),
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
