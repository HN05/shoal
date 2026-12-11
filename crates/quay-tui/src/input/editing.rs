use unicode_width::UnicodeWidthStr as _;

/// A change to a text field, by where its cursor is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Insert(char),
    Backspace,
    Delete,
    DeleteWord,
    DeleteToStart,
    DeleteToEnd,
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
    Up,
    Down,
}

/// A text field's text with its cursor, a byte offset at a character's
/// start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    pub cursor: usize,
}

impl Field {
    /// `text` with the cursor at `cursor`, or at the nearest character's
    /// start before it when the text changed under it.
    pub fn new(text: &str, cursor: usize) -> Self {
        let mut cursor = cursor.min(text.len());
        while !text.is_char_boundary(cursor) {
            cursor -= 1;
        }
        Self {
            text: text.to_owned(),
            cursor,
        }
    }

    pub fn apply(mut self, edit: Edit) -> Self {
        match edit {
            Edit::Insert(character) => {
                self.text.insert(self.cursor, character);
                self.cursor += character.len_utf8();
            }
            Edit::Backspace => self.delete(self.previous()..self.cursor),
            Edit::Delete => self.delete(self.cursor..self.next()),
            Edit::DeleteWord => self.delete(self.word_start()..self.cursor),
            Edit::DeleteToStart => self.delete(self.line_start()..self.cursor),
            Edit::DeleteToEnd => self.delete(self.cursor..self.line_end()),
            Edit::Left => self.cursor = self.previous(),
            Edit::Right => self.cursor = self.next(),
            Edit::WordLeft => self.cursor = self.word_start(),
            Edit::WordRight => self.cursor = self.word_end(),
            Edit::Home => self.cursor = self.line_start(),
            Edit::End => self.cursor = self.line_end(),
            Edit::Up => self.cursor = self.line_above().unwrap_or(0),
            Edit::Down => self.cursor = self.line_below().unwrap_or(self.text.len()),
        }
        self
    }

    pub fn insert(mut self, text: &str) -> Self {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
        self
    }

    fn delete(&mut self, range: std::ops::Range<usize>) {
        self.cursor = range.start;
        self.text.replace_range(range, "");
    }

    fn previous(&self) -> usize {
        (self.text[..self.cursor].char_indices().next_back()).map_or(0, |(index, _)| index)
    }

    fn next(&self) -> usize {
        (self.text[self.cursor..].chars().next())
            .map_or(self.cursor, |character| self.cursor + character.len_utf8())
    }

    fn word_start(&self) -> usize {
        let before = self.text[..self.cursor].trim_end();
        (before.char_indices().rev())
            .find(|(_, character)| character.is_whitespace())
            .map_or(0, |(index, character)| index + character.len_utf8())
    }

    fn word_end(&self) -> usize {
        let after = &self.text[self.cursor..];
        let skipped = after.len() - after.trim_start().len();
        (after[skipped..].char_indices())
            .find(|(_, character)| character.is_whitespace())
            .map_or(self.text.len(), |(index, _)| self.cursor + skipped + index)
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor]
            .rfind('\n')
            .map_or(0, |index| index + 1)
    }

    fn line_end(&self) -> usize {
        (self.text[self.cursor..].find('\n')).map_or(self.text.len(), |index| self.cursor + index)
    }

    /// The offset on the line above the cursor's at the cursor's column,
    /// or at that line's end when it is shorter.
    fn line_above(&self) -> Option<usize> {
        let start = self.line_start();
        let above_end = start.checked_sub(1)?;
        let above_start = self.text[..above_end]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        Some(at_column(&self.text, above_start..above_end, self.column()))
    }

    fn line_below(&self) -> Option<usize> {
        let below_start = self.line_end() + 1;
        if below_start > self.text.len() {
            return None;
        }
        let below_end = (self.text[below_start..].find('\n'))
            .map_or(self.text.len(), |index| below_start + index);
        Some(at_column(&self.text, below_start..below_end, self.column()))
    }

    fn column(&self) -> usize {
        self.text[self.line_start()..self.cursor].width()
    }
}

/// The offset in `line`, a line of `text`, whose text before it is `column`
/// wide, or the line's end.
fn at_column(text: &str, line: std::ops::Range<usize>, column: usize) -> usize {
    let mut used = 0;
    for (index, character) in text[line.clone()].char_indices() {
        if used >= column {
            return line.start + index;
        }
        used += unicode_width::UnicodeWidthChar::width(character).unwrap_or(0);
    }
    line.end
}

#[cfg(test)]
mod tests;
