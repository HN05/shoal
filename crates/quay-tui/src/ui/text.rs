use ratatui::{
    style::Style,
    text::{Line, Span},
};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

pub fn width(spans: &[Span]) -> usize {
    spans.iter().map(|span| span.content.width()).sum()
}

/// Wraps `spans` to `columns`, starting the first line with `first` and
/// the others with `rest`. `\n` breaks a line.
pub fn wrap(
    spans: &[Span<'static>],
    columns: usize,
    first: &[Span<'static>],
    rest: &[Span<'static>],
) -> Vec<Line<'static>> {
    let mut wrapping = Wrapping::new(columns, first, rest);
    for span in spans {
        for piece in pieces(&span.content) {
            wrapping.take(piece, span.style);
        }
    }
    wrapping.lines()
}

/// The lines wrapped so far, and the one being filled.
struct Wrapping<'a> {
    columns: usize,
    /// What starts every line but the first.
    rest: &'a [Span<'static>],
    lines: Vec<Line<'static>>,
    line: Vec<Span<'static>>,
    /// How wide what starts the line is.
    start: usize,
    /// How wide the line is so far.
    used: usize,
    /// The spaces before the next word. They wait for it, so none end a
    /// wrapped line.
    space: Option<Span<'static>>,
}

impl<'a> Wrapping<'a> {
    fn new(columns: usize, first: &[Span<'static>], rest: &'a [Span<'static>]) -> Self {
        Self {
            columns,
            rest,
            lines: Vec::new(),
            line: first.to_vec(),
            start: width(first),
            used: width(first),
            space: None,
        }
    }

    /// Take a word, a run of spaces or a line break.
    fn take(&mut self, piece: &str, style: Style) {
        match piece {
            "\n" => self.break_line(),
            spaces if spaces.starts_with(char::is_whitespace) => self.hold(spaces, style),
            word => self.word(word, style),
        }
    }

    fn lines(mut self) -> Vec<Line<'static>> {
        self.lines.push(Line::from(self.line));
        self.lines
    }

    /// End the line, without the spaces that wait.
    fn break_line(&mut self) {
        self.space = None;
        let line = std::mem::replace(&mut self.line, self.rest.to_vec());
        self.lines.push(Line::from(line));
        self.start = width(self.rest);
        self.used = self.start;
    }

    /// Keep `spaces` for the next word, unless they would start the line.
    fn hold(&mut self, spaces: &str, style: Style) {
        if self.used > self.start {
            self.space = Some(Span::styled(spaces.to_owned(), style));
        }
    }

    /// Add `word` after the spaces that wait: on the next line when it
    /// fits a line of its own and not this one, or when the spaces leave
    /// it no room on this one, and broken where a line ends when it fits
    /// none.
    fn word(&mut self, word: &str, style: Style) {
        let word_width = word.width();
        let space_width = self.space.as_ref().map_or(0, |space| space.content.width());
        let overflows = self.used + space_width + word_width > self.columns;
        let fits_a_line = word_width <= self.columns.saturating_sub(width(self.rest));
        let spaces_fill_the_line = self.used + space_width >= self.columns;
        if overflows && (fits_a_line || spaces_fill_the_line) && self.used > self.start {
            self.break_line();
        }
        if let Some(space) = self.space.take() {
            self.used += space.content.width();
            self.line.push(space);
        }
        if self.used + word_width > self.columns {
            return self.long_word(word, style);
        }
        self.line.push(Span::styled(word.to_owned(), style));
        self.used += word_width;
    }

    /// Add a word longer than a line, which breaks wherever a line ends.
    fn long_word(&mut self, word: &str, style: Style) {
        let mut chunk = String::new();
        for character in word.chars() {
            let character_width = character.width().unwrap_or(0);
            if self.used + character_width > self.columns && self.used > self.start {
                self.line
                    .push(Span::styled(std::mem::take(&mut chunk), style));
                self.break_line();
            }
            chunk.push(character);
            self.used += character_width;
        }
        self.line.push(Span::styled(chunk, style));
    }
}

/// Splits text into words, runs of spaces, and line breaks.
fn pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut previous: Option<bool> = None;
    for (index, character) in text.char_indices() {
        if character == '\n' {
            if start < index {
                pieces.push(&text[start..index]);
            }
            pieces.push("\n");
            start = index + 1;
            previous = None;
            continue;
        }
        let space = character.is_whitespace();
        if previous.is_some_and(|previous| previous != space) {
            pieces.push(&text[start..index]);
            start = index;
        }
        previous = Some(space);
    }
    if start < text.len() {
        pieces.push(&text[start..]);
    }
    pieces
}

/// Cuts a line of text to `columns`, ending with `…` when it was longer.
pub fn truncate(text: &str, columns: usize) -> String {
    let text = text.lines().next().unwrap_or_default();
    if text.width() <= columns {
        return text.to_owned();
    }
    let mut result = String::new();
    let mut used = 0;
    for character in text.chars() {
        let character_width = character.width().unwrap_or(0);
        if used + character_width + 1 > columns {
            break;
        }
        result.push(character);
        used += character_width;
    }
    result.push('…');
    result
}

#[cfg(test)]
mod tests;
