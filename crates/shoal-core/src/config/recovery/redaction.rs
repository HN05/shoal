use std::ops::Range;

use toml::de::{DeTable, DeValue};

use crate::redaction::{REDACTED, credential_name};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protection {
    Visible,
    Container,
    Forges,
    Forge,
    Excerpt,
    Credential,
}

impl Protection {
    fn field(self, key: &str) -> Self {
        if self == Self::Credential {
            return self;
        }
        if self == Self::Forges {
            return Self::Forge;
        }
        let key = key.to_ascii_lowercase();
        if (self == Self::Forge && key == "type")
            || (!matches!(self, Self::Container | Self::Forge)
                && matches!(key.as_str(), "secret" | "signature" | "signature_header"))
        {
            Self::Excerpt
        } else if key == "forges" {
            Self::Forges
        } else if matches!(key.as_str(), "secrets" | "proxies" | "provider") {
            Self::Container
        } else if credential_name(&key)
            || matches!(key.as_str(), "env" | "value" | "upstream" | "url")
        {
            Self::Credential
        } else {
            self
        }
    }
}

#[derive(Default)]
pub(super) struct Reasons(Vec<String>);

impl Reasons {
    pub(super) fn read<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut reasons = Self(
            texts
                .into_iter()
                .filter_map(Source::read)
                .flat_map(|source| source.values.0)
                .collect(),
        );
        reasons.order();
        reasons
    }

    fn order(&mut self) {
        self.0.sort_by_key(|value| std::cmp::Reverse(value.len()));
        self.0.dedup();
    }

    pub(super) fn redact(&self, mut reason: String) -> String {
        for value in &self.0 {
            reason = reason.replace(value, REDACTED);
        }
        reason
    }
}

#[derive(Default)]
pub(super) struct Source {
    spans: Vec<Range<usize>>,
    values: Reasons,
}

impl Source {
    pub(super) fn read(text: &str) -> Option<Self> {
        let table = DeTable::parse(text).ok()?;
        let mut source = Self::default();
        source.table(text, table.get_ref(), Protection::Visible);
        source.values.order();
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
            DeValue::Table(table) => {
                let reference = table.len() == 1
                    && matches!(
                        table.get("same_as").map(|value| value.get_ref()),
                        Some(DeValue::String(_))
                    );
                self.table(
                    text,
                    table,
                    if reference && protection != Protection::Visible {
                        Protection::Excerpt
                    } else {
                        protection
                    },
                );
            }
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
                if protection != Protection::Excerpt && !value.is_empty() {
                    self.values.0.push(format!("{value:?}"));
                    if let Some(raw) = text.get(span.clone()) {
                        self.values.0.push(raw.to_owned());
                    }
                    self.values.0.push(value);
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

    pub(super) fn reason(&self, reason: String) -> String {
        self.values.redact(reason)
    }
}
