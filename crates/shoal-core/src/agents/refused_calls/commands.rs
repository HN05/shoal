//! The simple commands of shell text, read as far as telling one command
//! from several needs: words, quotes, operators, comments and here-documents.
//! It expands nothing.
use std::{iter::Peekable, str::Chars};

/// What shell text runs.
#[derive(Debug, Default)]
pub(super) struct Commands {
    /// Each simple command's words, unquoted, in order, keywords such as
    /// `do` included.
    pub(super) commands: Vec<Vec<String>>,
    /// Whether the text substitutes a command's output or opens a subshell,
    /// whose commands join [`Self::commands`] as if they ran beside it.
    pub(super) substitutes: bool,
}

/// The commands `text` runs.
pub(super) fn parse(text: &str) -> Commands {
    let mut reader = Reader::new(text);
    reader.read();
    reader.parsed
}

/// The commands that the substitutions of `text`, read as a double-quoted
/// string without its quotes, run.
fn substituted(text: &str) -> Commands {
    let mut reader = Reader::new(text);
    reader.double_quoted(None);
    reader.parsed
}

struct Reader<'a> {
    chars: Peekable<Chars<'a>>,
    parsed: Commands,
    command: Vec<String>,
    /// The word being read; `Some("")` for an empty quoted word.
    word: Option<String>,
    /// Whether the word being read quotes or escapes any of its text.
    quoted: bool,
    /// Whether the next word ends a here-document's operator, and whether
    /// that operator strips the body's leading tabs.
    delimiter_next: Option<bool>,
    /// The here-documents whose bodies follow the current line.
    heredocs: Vec<Heredoc>,
}

struct Heredoc {
    delimiter: String,
    strip_tabs: bool,
    /// Whether its body substitutes commands, as it does unless its
    /// delimiter is quoted.
    expands: bool,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Reader {
            chars: text.chars().peekable(),
            parsed: Commands::default(),
            command: Vec::new(),
            word: None,
            quoted: false,
            delimiter_next: None,
            heredocs: Vec::new(),
        }
    }

    fn read(&mut self) {
        while let Some(c) = self.chars.next() {
            match c {
                '\\' => self.escaped(),
                '\'' => self.single_quoted(),
                '"' => self.double_quoted(Some('"')),
                '`' => self.substitution(),
                '$' if self.chars.peek() == Some(&'(') => {
                    self.chars.next();
                    self.substitution();
                }
                '#' if self.word.is_none() => self.comment(),
                ' ' | '\t' => self.end_word(),
                '\n' => {
                    self.end_command();
                    self.heredoc_bodies();
                }
                ';' | ')' => self.end_command(),
                '(' => {
                    self.parsed.substitutes = true;
                    self.end_command();
                }
                '|' => {
                    self.chars.next_if(|&next| next == '|' || next == '&');
                    self.end_command();
                }
                '&' => self.ampersand(),
                '<' if self.chars.peek() == Some(&'<') => self.heredoc_operator(),
                _ => self.push(c),
            }
        }
        self.end_command();
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_with(String::new).push(c);
    }

    fn push_str(&mut self, text: &str) {
        self.word.get_or_insert_with(String::new).push_str(text);
    }

    fn escaped(&mut self) {
        self.quoted = true;
        match self.chars.next() {
            Some('\n') | None => {}
            Some(c) => self.push(c),
        }
    }

    fn single_quoted(&mut self) {
        self.quoted = true;
        let word = self.word.get_or_insert_with(String::new);
        for c in self.chars.by_ref() {
            if c == '\'' {
                break;
            }
            word.push(c);
        }
    }

    /// A double-quoted string up to `closing`, whose substitutions add
    /// their commands without ending the word.
    fn double_quoted(&mut self, closing: Option<char>) {
        self.quoted = true;
        self.word.get_or_insert_with(String::new);
        while let Some(c) = self.chars.next() {
            match c {
                _ if Some(c) == closing => break,
                '\\' => match self.chars.next() {
                    Some(c @ ('$' | '`' | '"' | '\\')) => self.push(c),
                    Some('\n') | None => {}
                    Some(c) => {
                        self.push('\\');
                        self.push(c);
                    }
                },
                '`' => self.quoted_substitution("`", '`'),
                '$' if self.chars.peek() == Some(&'(') => {
                    self.chars.next();
                    self.quoted_substitution("$(", ')');
                }
                _ => self.push(c),
            }
        }
    }

    /// A command substitution inside quotes, from `opening` up to
    /// `closing`, which stays in the word and whose commands join the text's.
    fn quoted_substitution(&mut self, opening: &str, closing: char) {
        let text = self.substitution_text(closing);
        self.push_str(&format!("{opening}{text}{closing}"));
        self.add(parse(&text));
    }

    /// A substitution's text up to `closing`, which a nested parenthesis or
    /// a quote does not end.
    fn substitution_text(&mut self, closing: char) -> String {
        let mut text = String::new();
        let mut depth = 0;
        let mut quote = None;
        while let Some(c) = self.chars.next() {
            match (quote, c) {
                (Some('\''), '\'') => quote = None,
                (Some('\''), _) => {}
                (_, '\\') => {
                    text.push(c);
                    text.extend(self.chars.next());
                    continue;
                }
                (Some('"'), '"') => quote = None,
                (Some(_), _) => {}
                (None, '\'' | '"') => quote = Some(c),
                (None, '(') if closing == ')' => depth += 1,
                (None, _) if c == closing && depth == 0 => return text,
                (None, ')') if closing == ')' => depth -= 1,
                (None, _) => {}
            }
            text.push(c);
        }
        text
    }

    fn add(&mut self, nested: Commands) {
        self.parsed.substitutes = true;
        self.parsed.commands.extend(nested.commands);
    }

    /// A command substitution outside quotes: its commands follow as their
    /// own, and its end ends one as `)` does.
    fn substitution(&mut self) {
        self.parsed.substitutes = true;
        self.end_command();
    }

    fn comment(&mut self) {
        while self.chars.next_if(|&c| c != '\n').is_some() {}
    }

    /// `&` ends a command, except in a redirection such as `2>&1` or `&>`.
    fn ampersand(&mut self) {
        let redirects = (self.word.as_deref()).is_some_and(|word| word.ends_with(['>', '<']));
        if redirects || self.chars.peek() == Some(&'>') {
            self.push('&');
            return;
        }
        self.chars.next_if_eq(&'&');
        self.end_command();
    }

    /// `<<` or `<<-`, whose next word names where the body ends; `<<<`
    /// stays in the word as the operator that passes its operand instead.
    fn heredoc_operator(&mut self) {
        self.chars.next();
        if self.chars.next_if_eq(&'<').is_some() {
            self.push_str("<<<");
            return;
        }
        self.end_word();
        self.delimiter_next = Some(self.chars.next_if_eq(&'-').is_some());
    }

    /// The bodies of the line's here-documents, which are text whose
    /// substitutions alone run commands.
    fn heredoc_bodies(&mut self) {
        for heredoc in std::mem::take(&mut self.heredocs) {
            let body = self.heredoc_body(&heredoc);
            let nested = substituted(&body);
            if heredoc.expands && !nested.commands.is_empty() {
                self.add(nested);
            }
        }
    }

    /// A here-document's body up to its delimiter's line.
    fn heredoc_body(&mut self, heredoc: &Heredoc) -> String {
        let mut body = String::new();
        loop {
            let line: String = std::iter::from_fn(|| self.chars.next_if(|&c| c != '\n')).collect();
            let ended = self.chars.next().is_none();
            let line = if heredoc.strip_tabs {
                line.trim_start_matches('\t')
            } else {
                &line
            };
            if line == heredoc.delimiter || ended {
                return body;
            }
            body.push_str(line);
            body.push('\n');
        }
    }

    fn end_word(&mut self) {
        let quoted = std::mem::take(&mut self.quoted);
        let Some(word) = self.word.take() else {
            return;
        };
        match self.delimiter_next.take() {
            Some(strip_tabs) => self.heredocs.push(Heredoc {
                delimiter: word,
                strip_tabs,
                expands: !quoted,
            }),
            None => self.command.push(word),
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.command.is_empty() {
            let command = std::mem::take(&mut self.command);
            self.parsed.commands.push(command);
        }
    }
}

#[cfg(test)]
mod tests;
