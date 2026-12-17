use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Label, LabelRefusal, LabelSource};

/// Six lowercase hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct LabelColor(String);

impl LabelColor {
    pub fn parse(text: &str) -> Result<Self> {
        let digits = text.strip_prefix('#').unwrap_or(text);
        if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("a label color is six hexadecimal digits, such as d73a4a or #d73a4a, not {text}");
        }
        Ok(Self(digits.to_ascii_lowercase()))
    }

    pub fn digits(&self) -> &str {
        &self.0
    }

    /// The `#rrggbb` form that [`super::Label::color`] takes.
    pub fn hash_prefixed(&self) -> String {
        format!("#{}", self.0)
    }
}

impl Default for LabelColor {
    fn default() -> Self {
        Self("ededed".into())
    }
}

impl TryFrom<String> for LabelColor {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        Self::parse(&text)
    }
}

impl From<LabelColor> for String {
    fn from(color: LabelColor) -> Self {
        color.0
    }
}

/// `exclusive` asks for a setting explicitly; without it, a new label is
/// exclusive only where its forge derives that from the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewLabel {
    pub name: String,
    pub color: LabelColor,
    pub description: String,
    pub exclusive: Option<bool>,
}

impl NewLabel {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            color: LabelColor::default(),
            description: String::new(),
            exclusive: None,
        }
    }

    pub fn check(&self) -> Result<(), LabelRefusal> {
        check_name(&self.name)
    }

    /// Whether `label` is the repository's own label as creating this one
    /// makes it.
    pub fn made(&self, label: &Label) -> bool {
        label.source == LabelSource::Repository
            && label.name == self.name
            && label
                .color
                .eq_ignore_ascii_case(&self.color.hash_prefixed())
            && label.description == self.description
            && self
                .exclusive
                .is_none_or(|exclusive| label.exclusive == exclusive)
    }
}

/// Each field left `None` keeps the label's current value. An empty
/// `description` clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LabelEdit {
    pub name: Option<String>,
    pub color: Option<LabelColor>,
    pub description: Option<String>,
    pub exclusive: Option<bool>,
}

impl LabelEdit {
    pub fn check(&self, current: &str) -> Result<(), LabelRefusal> {
        if *self == Self::default() {
            return Err(LabelRefusal::Unchanged {
                name: current.into(),
            });
        }
        self.name.as_deref().map_or(Ok(()), check_name)
    }

    /// Whether `label` is `current` as this edit leaves it.
    pub fn made(&self, current: &Label, label: &Label) -> bool {
        let color = |color: &LabelColor| label.color.eq_ignore_ascii_case(&color.hash_prefixed());
        label.name == *self.name.as_ref().unwrap_or(&current.name)
            && self.color.as_ref().is_none_or(color)
            && (self.description.as_ref())
                .is_none_or(|description| label.description == *description)
            && self
                .exclusive
                .is_none_or(|exclusive| label.exclusive == exclusive)
    }
}

fn check_name(name: &str) -> Result<(), LabelRefusal> {
    match name.trim() {
        "" => Err(LabelRefusal::BlankName),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
