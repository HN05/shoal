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
    let mut reader = Reader {
        chars: text.chars().peekable(),
        parsed: Commands::default(),
        command: Vec::new(),
        word: None,
        delimiter_next: None,
        heredocs: Vec::new(),
    };
    reader.read();
    reader.parsed
}

struct Reader<'a> {
    chars: Peekable<Chars<'a>>,
    parsed: Commands,
    command: Vec<String>,
    /// The word being read; `Some("")` for an empty quoted word.
    word: Option<String>,
    /// Whether the next word ends a here-document's operator, and whether
    /// that operator strips the body's leading tabs.
    delimiter_next: Option<bool>,
    /// The here-documents whose bodies follow the current line.
    heredocs: Vec<(String, bool)>,
}

impl Reader<'_> {
    fn read(&mut self) {
        while let Some(c) = self.chars.next() {
            match c {
                '\\' => self.escaped(),
                '\'' => self.single_quoted(),
                '"' => self.double_quoted(),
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

    fn escaped(&mut self) {
        match self.chars.next() {
            Some('\n') | None => {}
            Some(c) => self.push(c),
        }
    }

    fn single_quoted(&mut self) {
        let word = self.word.get_or_insert_with(String::new);
        for c in self.chars.by_ref() {
            if c == '\'' {
                break;
            }
            word.push(c);
        }
    }

    /// A double-quoted string, whose substitutions mark the text without
    /// ending the word.
    fn double_quoted(&mut self) {
        self.word.get_or_insert_with(String::new);
        while let Some(c) = self.chars.next() {
            match c {
                '"' => break,
                '\\' => match self.chars.next() {
                    Some(c @ ('$' | '`' | '"' | '\\')) => self.push(c),
                    Some('\n') | None => {}
                    Some(c) => {
                        self.push('\\');
                        self.push(c);
                    }
                },
                '`' => self.parsed.substitutes = true,
                '$' if self.chars.peek() == Some(&'(') => {
                    self.parsed.substitutes = true;
                    self.push(c);
                }
                _ => self.push(c),
            }
        }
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
    /// passes that word instead.
    fn heredoc_operator(&mut self) {
        self.chars.next();
        if self.chars.next_if_eq(&'<').is_some() {
            return;
        }
        self.end_word();
        self.delimiter_next = Some(self.chars.next_if_eq(&'-').is_some());
    }

    /// The bodies of the line's here-documents, which are text, not commands.
    fn heredoc_bodies(&mut self) {
        for (delimiter, strip_tabs) in std::mem::take(&mut self.heredocs) {
            loop {
                let line: String =
                    std::iter::from_fn(|| self.chars.next_if(|&c| c != '\n')).collect();
                let ended = self.chars.next().is_none();
                let line = if strip_tabs {
                    line.trim_start_matches('\t')
                } else {
                    &line
                };
                if line == delimiter || ended {
                    break;
                }
            }
        }
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        match self.delimiter_next.take() {
            Some(strip_tabs) => self.heredocs.push((word, strip_tabs)),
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
