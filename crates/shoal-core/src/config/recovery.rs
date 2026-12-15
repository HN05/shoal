//! Runtime config recovery uses the strict parser and validators, removing
//! rejected values only from an in-memory copy.
use std::{ops::Range, path::PathBuf};

use crate::config_error::Setting;
use anyhow::{Context, Result};
use toml::de::{DeTable, DeValue};

mod diagnostic;
mod redaction;
use diagnostic::diagnostic;
pub use diagnostic::{Diagnostic, REPAIR_GUIDANCE};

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
    pub(crate) signing_secrets: super::signing_secrets::Exclusions,
}

impl Source {
    pub(crate) fn new(file: PathBuf, text: String, diagnostics: &mut Vec<Diagnostic>) -> Self {
        let (values, signing_secrets) = match toml::from_str(&text) {
            Ok(values) => {
                let signing_secrets = super::signing_secrets::Exclusions::read(&values);
                (values, signing_secrets)
            }
            Err(error) => {
                let error: toml::de::Error = error;
                diagnostics.push(diagnostic(
                    &file,
                    &text,
                    Vec::new(),
                    error.span(),
                    error.message().to_owned(),
                ));
                (
                    toml::Value::Table(Default::default()),
                    super::signing_secrets::Exclusions::All,
                )
            }
        };
        Self {
            file,
            original: text,
            values,
            signing_secrets,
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
                .and_then(|error| super::parse::setting_at(&text, error))
                .or_else(|| {
                    error.downcast_ref::<Setting>().and_then(|setting| {
                        setting
                            .paths
                            .iter()
                            .find_map(|path| self.owning_setting(path))
                            .map(<[String]>::to_vec)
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
            signing_secrets: super::signing_secrets::Exclusions::read(&values),
            values,
        })
    }

    fn owning_setting<'a>(&self, path: &'a [String]) -> Option<&'a [String]> {
        let mut value = &self.values;
        for (index, key) in path.iter().enumerate() {
            value = value.get(key)?;
            if let Some(table) = value.as_table()
                && table.len() == 1
                && matches!(table.get("same_as"), Some(toml::Value::String(_)))
            {
                return Some(&path[..=index]);
            }
        }
        Some(path)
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
    let mut result = check(sources);
    if diagnostics.is_empty() && result.is_ok() {
        return result;
    }
    let reasons = reason_redactions(sources)?;
    for diagnostic in diagnostics.iter_mut() {
        diagnostic.reason = reasons.redact(std::mem::take(&mut diagnostic.reason));
    }
    loop {
        let error = match result {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        let Some(mut ignored) = skip_rejected(sources, &error) else {
            return Err(error);
        };
        ignored.reason = reasons.redact(ignored.reason);
        diagnostics.push(ignored);
        result = check(sources);
    }
}

fn reason_redactions(sources: &[Source]) -> Result<redaction::Reasons> {
    let written = sources
        .iter()
        .map(|source| toml::to_string(&source.values))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(redaction::Reasons::read(
        sources
            .iter()
            .map(|source| source.original.as_str())
            .chain(written.iter().map(String::as_str)),
    ))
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
        if let Some(path) = paths.iter().find_map(|path| source.owning_setting(path)) {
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

#[cfg(test)]
mod tests;
