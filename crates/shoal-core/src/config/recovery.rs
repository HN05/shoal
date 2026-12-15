//! Runtime config recovery uses the strict parser and validators, removing
//! rejected values only from an in-memory copy.
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use crate::config_error::Setting;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use toml::de::{DeTable, DeValue};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Diagnostic {
    pub file: PathBuf,
    pub setting: Vec<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub reason: String,
}

impl Diagnostic {
    pub fn message(&self) -> String {
        let location = match (self.line, self.column) {
            (Some(line), Some(column)) => format!(":{line}:{column}"),
            _ => String::new(),
        };
        let ignored = if self.setting.is_empty() {
            "file".to_owned()
        } else {
            self.setting
                .iter()
                .map(|key| toml_edit::Key::new(key.as_str()).to_string())
                .collect::<Vec<_>>()
                .join(".")
        };
        format!(
            "Shoal ignored {ignored} in {}{location}: {}. Lower layers or built-in defaults apply. Fix the file, then run shoal config reload for global files; repository and worktree files apply on the next read. shoal config check reports remaining errors.",
            self.file.display(),
            self.reason
        )
    }
}

#[derive(Debug)]
struct Located {
    file: PathBuf,
    setting: Vec<String>,
}
impl std::fmt::Display for Located {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.file.display().fmt(f)
    }
}
impl std::error::Error for Located {}

pub(crate) struct Source {
    file: PathBuf,
    original: String,
    values: toml::Value,
}

impl Source {
    pub(crate) fn new(file: PathBuf, text: String, diagnostics: &mut Vec<Diagnostic>) -> Self {
        let values = match toml::from_str(&text) {
            Ok(values) => values,
            Err(error) => {
                let error: toml::de::Error = error;
                diagnostics.push(diagnostic(
                    &file,
                    &text,
                    Vec::new(),
                    error.span(),
                    error.message().to_owned(),
                ));
                toml::Value::Table(Default::default())
            }
        };
        Self {
            file,
            original: text,
            values,
        }
    }

    pub(crate) fn read(file: PathBuf, diagnostics: &mut Vec<Diagnostic>) -> Result<Self> {
        let text = crate::fsutil::read_optional(&file)
            .with_context(|| format!("read {}", file.display()))?
            .unwrap_or_default();
        Ok(Self::new(file, text, diagnostics))
    }

    pub(crate) fn read_global(file: PathBuf, diagnostics: &mut Vec<Diagnostic>) -> Result<Self> {
        let mut source = Self::read(file, diagnostics)?;
        if let Some(upgraded) = crate::config_file::upgrade::upgrade(&source.original) {
            source.values = toml::from_str(&upgraded)?;
        }
        Ok(source)
    }

    pub(crate) fn parse<T>(&self, parse: impl FnOnce(&str) -> Result<T>) -> Result<T> {
        let text = toml::to_string(&self.values)?;
        parse(&text).map_err(|error| {
            let setting = error
                .downcast_ref::<toml::de::Error>()
                .and_then(|error| error.span())
                .and_then(|span| {
                    DeTable::parse(&text)
                        .ok()
                        .and_then(|root| path_at(root.get_ref(), &span))
                })
                .or_else(|| {
                    error.downcast_ref::<Setting>().and_then(|setting| {
                        setting
                            .paths
                            .iter()
                            .find(|path| self.contains(path))
                            .cloned()
                    })
                });
            match setting {
                Some(setting) => error.context(Located {
                    file: self.file.clone(),
                    setting,
                }),
                None => error,
            }
        })
    }

    pub(crate) fn repository(file: PathBuf, config: &super::repo::RepoConfig) -> Result<Self> {
        let mut values = toml::Value::try_from(config)?;
        remove_unset_sections(
            &mut values,
            &toml::Value::try_from(super::repo::RepoConfig::default())?,
        );
        values
            .as_table_mut()
            .context("repository config is a table")?
            .remove("same_as");
        config.same_as.restore(&mut values);
        let original = crate::fsutil::read_optional(&file)
            .ok()
            .flatten()
            .unwrap_or_default();
        Ok(Self {
            file,
            original,
            values,
        })
    }

    fn contains(&self, path: &[String]) -> bool {
        lookup(&self.values, path).is_some()
    }

    fn discard(&mut self, path: &[String], reason: String) -> Option<Diagnostic> {
        let span = DeTable::parse(&self.original)
            .ok()
            .and_then(|root| span_of(root.get_ref(), path));
        let (last, parents) = path.split_last()?;
        let parent = parents
            .iter()
            .try_fold(&mut self.values, |value, key| value.get_mut(key))?;
        parent.as_table_mut()?.remove(last)?;
        Some(diagnostic(
            &self.file,
            &self.original,
            path.to_vec(),
            span,
            reason,
        ))
    }
}

pub(crate) fn recover<T, const N: usize>(
    sources: &mut [Source; N],
    diagnostics: &mut Vec<Diagnostic>,
    check: impl Fn(&[Source; N]) -> Result<T>,
) -> Result<T> {
    loop {
        let error = match check(sources) {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        let Some(ignored) = skip_rejected(sources, &error) else {
            return Err(error);
        };
        diagnostics.push(ignored);
    }
}

fn skip_rejected(sources: &mut [Source], error: &anyhow::Error) -> Option<Diagnostic> {
    let located = error.downcast_ref::<Located>();
    let paths: Vec<&[String]> = match located {
        Some(located) => vec![&located.setting],
        None => error
            .downcast_ref::<Setting>()?
            .paths
            .iter()
            .map(Vec::as_slice)
            .collect(),
    };
    let cause = error.root_cause();
    let reason = cause
        .downcast_ref::<toml::de::Error>()
        .map_or_else(|| cause.to_string(), |error| error.message().to_owned());
    for source in sources.iter_mut().rev() {
        if located.is_some_and(|located| located.file != source.file) {
            continue;
        }
        if let Some(path) = paths.iter().find(|path| source.contains(path)) {
            return source.discard(path, reason);
        }
    }
    None
}

fn remove_unset_sections(value: &mut toml::Value, defaults: &toml::Value) {
    let (Some(table), Some(defaults)) = (value.as_table_mut(), defaults.as_table()) else {
        return;
    };
    table.retain(|key, value| {
        let Some(default) = defaults.get(key) else {
            return true;
        };
        if *value == *default {
            return false;
        }
        remove_unset_sections(value, default);
        true
    });
}

fn lookup<'a>(value: &'a toml::Value, path: &[String]) -> Option<&'a toml::Value> {
    path.iter().try_fold(value, |value, key| value.get(key))
}

fn path_at(table: &DeTable<'_>, span: &Range<usize>) -> Option<Vec<String>> {
    let covers = |range: Range<usize>| range.start <= span.start && range.end >= span.end;
    if let Some((key, _)) = table.iter().find(|(key, _)| covers(key.span())) {
        return Some(vec![key.get_ref().to_string()]);
    }
    for (key, value) in table.iter() {
        if let DeValue::Table(table) = value.get_ref()
            && let Some(inner) = path_at(table, span)
        {
            return Some(
                std::iter::once(key.get_ref().to_string())
                    .chain(inner)
                    .collect(),
            );
        }
    }
    table
        .iter()
        .find(|(_, value)| covers(value.span()))
        .map(|(key, _)| vec![key.get_ref().to_string()])
}

fn span_of(table: &DeTable<'_>, path: &[String]) -> Option<Range<usize>> {
    let (first, rest) = path.split_first()?;
    let (key, value) = table.iter().find(|(key, _)| key.get_ref() == first)?;
    if rest.is_empty() {
        return Some(key.span());
    }
    match value.get_ref() {
        DeValue::Table(table) => span_of(table, rest),
        _ => None,
    }
}

fn diagnostic(
    file: &Path,
    text: &str,
    setting: Vec<String>,
    span: Option<Range<usize>>,
    reason: String,
) -> Diagnostic {
    let before = span.and_then(|span| text.get(..span.start));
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
    }
}

#[cfg(test)]
mod tests;
