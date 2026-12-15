use std::ops::Range;

use toml::de::{DeTable, DeValue};

use crate::redaction::{REDACTED, credential_name};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protection {
    Visible,
    Excerpt,
    Credential,
}

impl Protection {
    fn field(self, key: &str) -> Self {
        if self == Self::Credential {
            return self;
        }
        let key = key.to_ascii_lowercase();
        if matches!(key.as_str(), "env" | "value" | "upstream" | "url")
            || (credential_name(&key)
                && !matches!(
                    key.as_str(),
                    "secret" | "secrets" | "signature" | "signature_header"
                ))
        {
            Self::Credential
        } else if credential_name(&key) || matches!(key.as_str(), "forges" | "proxies" | "provider")
        {
            Self::Excerpt
        } else {
            self
        }
    }
}

#[derive(Default)]
pub(super) struct Source {
    spans: Vec<Range<usize>>,
    values: Vec<String>,
}

impl Source {
    pub(super) fn read(text: &str) -> Option<Self> {
        let table = DeTable::parse(text).ok()?;
        let mut source = Self::default();
        source.table(text, table.get_ref(), Protection::Visible);
        source
            .values
            .sort_by_key(|value| std::cmp::Reverse(value.len()));
        source.values.dedup();
        Some(source)
    }

    fn table(&mut self, text: &str, table: &DeTable<'_>, protection: Protection) {
        for (key, value) in table.iter() {
            self.value(
                text,
                value.get_ref(),
                value.span(),
                protection.field(key.get_ref()),
            );
        }
    }

    fn value(
        &mut self,
        text: &str,
        value: &DeValue<'_>,
        span: Range<usize>,
        protection: Protection,
    ) {
        match value {
            DeValue::Table(table) => self.table(text, table, protection),
            DeValue::Array(array) => {
                for value in array.iter() {
                    self.value(text, value.get_ref(), value.span(), protection);
                }
            }
            _ if protection != Protection::Visible => {
                let value = match value {
                    DeValue::String(value) => value.to_string(),
                    _ => text.get(span.clone()).unwrap_or_default().to_owned(),
                };
                if protection == Protection::Credential && !value.is_empty() {
                    self.values.push(format!("{value:?}"));
                    if let Some(raw) = text.get(span.clone()) {
                        self.values.push(raw.to_owned());
                    }
                    self.values.push(value);
                }
                self.spans.push(span);
            }
            _ => {}
        }
    }

    pub(super) fn line(&self, line: &str, start: usize) -> String {
        line.char_indices()
            .map(|(offset, character)| {
                if self
                    .spans
                    .iter()
                    .any(|span| span.contains(&(start + offset)))
                {
                    '*'
                } else {
                    character
                }
            })
            .collect()
    }

    pub(super) fn reason(&self, mut reason: String) -> String {
        for value in &self.values {
            reason = reason.replace(value, REDACTED);
        }
        reason
    }
}
