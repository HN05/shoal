use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Diagnostic {
    pub file: PathBuf,
    pub setting: Vec<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub reason: String,
    #[serde(default)]
    pub source_excerpt: Option<String>,
}

impl Diagnostic {
    pub fn report(&self) -> String {
        let ignored = self.ignored();
        let detail = match &self.source_excerpt {
            Some(excerpt) => format!("{excerpt}{}", self.reason),
            None => match (self.line, self.column) {
                (Some(line), Some(column)) => {
                    format!("line {line}, column {column}\n{}", self.reason)
                }
                _ => self.reason.clone(),
            },
        };
        let detail = detail
            .lines()
            .map(|line| format!("  {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        format!("ignored {ignored}: {}\n{detail}", self.file.display())
    }

    pub fn message(&self) -> String {
        let location = match (self.line, self.column) {
            (Some(line), Some(column)) => format!(":{line}:{column}"),
            _ => String::new(),
        };
        let ignored = self.ignored();
        format!(
            "Shoal ignored {ignored} in {}{location}: {}. Lower layers or built-in defaults apply. Fix the file, then run shoal config reload for global files; repository and worktree files apply on the next read. shoal config check reports remaining errors.",
            self.file.display(),
            self.reason
        )
    }

    fn ignored(&self) -> String {
        if self.setting.is_empty() {
            "file".to_owned()
        } else {
            self.setting
                .iter()
                .map(|key| toml_edit::Key::new(key.as_str()).to_string())
                .collect::<Vec<_>>()
                .join(".")
        }
    }
}

pub(super) fn diagnostic(
    file: &Path,
    text: &str,
    setting: Vec<String>,
    span: Option<Range<usize>>,
    reason: String,
) -> Diagnostic {
    let before = span.as_ref().and_then(|span| text.get(..span.start));
    let redacted = super::redaction::Source::read(text);
    let reason = match &redacted {
        Some(source) => source.reason(reason),
        None => reason,
    };
    Diagnostic {
        file: file.to_owned(),
        setting,
        line: before.map(|before| before.bytes().filter(|byte| *byte == b'\n').count() + 1),
        column: before.map(|before| {
            before
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count()
                + 1
        }),
        reason,
        source_excerpt: span.and_then(|span| source_excerpt(text, span, redacted.as_ref()?)),
    }
}

fn source_excerpt(
    text: &str,
    span: Range<usize>,
    redacted: &super::redaction::Source,
) -> Option<String> {
    let before = text.get(..span.start)?;
    let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = before.rsplit('\n').next()?.chars().count() + 1;
    let content = text.split('\n').nth(line - 1)?;
    let start = before.rfind('\n').map_or(0, |offset| offset + 1);
    let content = redacted.line(content, start);
    let gutter = " ".repeat(line.to_string().len());
    let padding = " ".repeat(column - 1);
    let length = text.get(span)?.split('\n').next()?.chars().count().max(1);
    let highlight = "^".repeat(length);
    Some(format!(
        "TOML error at line {line}, column {column}\n{gutter} |\n{line} | {content}\n{gutter} | {padding}{highlight}\n"
    ))
}

#[cfg(test)]
mod tests;
