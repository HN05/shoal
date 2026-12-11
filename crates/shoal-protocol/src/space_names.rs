use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_selectors::{Current, Kind, Position, Selector};

use crate::validate::MAX_NAME_LEN;

/// The most terminal columns a space's name takes, so it fits a tab whatever
/// its script.
pub const MAX_SPACE_NAME_WIDTH: usize = 40;

/// The most bytes a space's name holds, which bounds the records that carry
/// it however many combining marks it has.
pub const MAX_SPACE_NAME_BYTES: usize = 160;

/// A name never selects a space and nothing is built from it, so names may
/// repeat. A name a record holds reads as it was stored, whatever rule it
/// predates.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(from = "String", into = "String")]
pub struct SpaceName(String);

impl SpaceName {
    pub fn parse(value: &str) -> Result<Self> {
        ensure!(
            !value.chars().any(forbidden),
            "a space's name is one line without control characters or bidirectional overrides"
        );
        let name = collapsed(value);
        ensure!(!name.is_empty(), "a space's name cannot be empty");
        ensure!(
            shoal_text::width(&name) <= MAX_SPACE_NAME_WIDTH && name.len() <= MAX_SPACE_NAME_BYTES,
            "a space's name is at most {MAX_SPACE_NAME_WIDTH} columns wide, a wide character counting as two, and {MAX_SPACE_NAME_BYTES} bytes"
        );
        Ok(Self(name))
    }

    pub fn derive(text: &str, fallback: &str) -> Self {
        let cleaned: String = (text.chars())
            .map(|c| if forbidden(c) { ' ' } else { c })
            .collect();
        let name = match collapsed(&cleaned) {
            name if name.is_empty() => fallback.to_owned(),
            name => name,
        };
        Self(shoal_text::cut(
            name,
            MAX_SPACE_NAME_WIDTH,
            MAX_SPACE_NAME_BYTES,
        ))
    }

    /// The name that takes the most bytes as JSON, for measuring the records
    /// that carry names: quotation marks, which JSON escapes, fill its
    /// columns, and tag characters, which take four bytes and no column, the
    /// rest of its bytes.
    pub fn longest() -> Self {
        let tags = (MAX_SPACE_NAME_BYTES - MAX_SPACE_NAME_WIDTH) / 4;
        let quotes = "\"".repeat(MAX_SPACE_NAME_WIDTH);
        Self(format!("{quotes}{}", "\u{E0001}".repeat(tags)))
    }

    /// The name as [`Self::parse`] reads it, refusing one a request sent
    /// that someone could not have set, since requests read names verbatim.
    pub fn checked(&self) -> Result<Self> {
        Self::parse(&self.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `c` cannot be part of a name: a control character, which would
/// corrupt the terminals that show it, or a bidirectional override, which
/// would make it read as other text.
fn forbidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn directory_name(text: &str) -> String {
    let mapped: String = text
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                true => c,
                false => '-',
            },
        )
        .collect();
    match mapped.trim_start_matches(['-', '_']) {
        "" => "workspace".to_owned(),
        name => name.chars().take(MAX_NAME_LEN).collect(),
    }
}

pub fn suffixed_directory(name: &str, suffix: u64) -> String {
    let suffix = match suffix {
        1 => String::new(),
        n => format!("-{n}"),
    };
    let kept = MAX_NAME_LEN.saturating_sub(suffix.len());
    let mut name: String = name.chars().take(kept).collect();
    name.push_str(&suffix);
    name
}

pub fn label(number: SpaceNumber, name: &SpaceName) -> String {
    format!("{} {name}", Selector::from(number))
}

pub fn join(names: &[SpaceName], separator: &str) -> String {
    let names: Vec<&str> = names.iter().map(SpaceName::as_str).collect();
    names.join(separator)
}

impl std::ops::Deref for SpaceName {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for SpaceName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl AsRef<std::ffi::OsStr> for SpaceName {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.0.as_ref()
    }
}

impl AsRef<std::path::Path> for SpaceName {
    fn as_ref(&self) -> &std::path::Path {
        self.0.as_ref()
    }
}

impl From<SpaceName> for std::ffi::OsString {
    fn from(name: SpaceName) -> Self {
        name.0.into()
    }
}

impl std::fmt::Display for SpaceName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::str::FromStr for SpaceName {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        Self::parse(value)
    }
}

#[cfg(feature = "clap")]
impl clap::builder::ValueParserFactory for SpaceName {
    type Parser = fn(&str) -> Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

impl From<String> for SpaceName {
    fn from(name: String) -> Self {
        Self(name)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl From<&str> for SpaceName {
    fn from(value: &str) -> Self {
        Self::parse(value).expect("a valid space name")
    }
}

impl From<SpaceName> for String {
    fn from(name: SpaceName) -> Self {
        name.0
    }
}

impl PartialEq<str> for SpaceName {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for SpaceName {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for SpaceName {
    fn eq(&self, other: &String) -> bool {
        &self.0 == other
    }
}

impl PartialEq<SpaceName> for str {
    fn eq(&self, other: &SpaceName) -> bool {
        self == other.0
    }
}

impl PartialEq<SpaceName> for &str {
    fn eq(&self, other: &SpaceName) -> bool {
        *self == other.0
    }
}

impl PartialEq<SpaceName> for String {
    fn eq(&self, other: &SpaceName) -> bool {
        *self == other.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub enum SpaceSelector {
    Number(SpaceNumber),
    Id(SpaceId),
    Previous,
    /// `.`, `..` or `s.`, which the CLI asks the daemon to resolve, from
    /// its working directory, before a request names the space.
    Current(Current),
}

impl SpaceSelector {
    pub const PREVIOUS: &str = "-";

    pub const POSITION: Position = Position::of(&[Kind::Space]);

    pub fn parse(text: &str) -> Result<Self> {
        if text == Self::PREVIOUS {
            return Ok(Self::Previous);
        }
        if let Some(current) = Self::POSITION.parse_current(text) {
            return Ok(Self::Current(current?));
        }
        if uuid::Uuid::try_parse(text).is_ok() {
            return Ok(Self::Id(SpaceId::from(text.to_owned())));
        }
        match Self::POSITION.parse(text)? {
            Selector::Space(number) => Ok(Self::Number(number)),
            other => unreachable!("a space's position took {other}"),
        }
    }

    fn read(text: &str) -> Self {
        Self::parse(text).unwrap_or_else(|_| Self::Id(SpaceId::from(text.to_owned())))
    }

    pub fn id(id: &SpaceId) -> Self {
        Self::Id(id.clone())
    }

    pub fn shown(id: &SpaceId, number: Option<SpaceNumber>) -> Self {
        number.map_or_else(|| Self::id(id), Self::Number)
    }

    /// The ID it gives; none for a number, which selects only a space that
    /// exists, never a removed one.
    pub fn given_id(&self) -> Option<&SpaceId> {
        match self {
            Self::Id(id) => Some(id),
            Self::Number(_) | Self::Previous | Self::Current(_) => None,
        }
    }

    pub fn selects(&self, id: &SpaceId, number: SpaceNumber) -> bool {
        match self {
            Self::Number(selected) => *selected == number,
            Self::Id(selected) => selected == id,
            Self::Previous | Self::Current(_) => false,
        }
    }

    pub fn selects_root(&self) -> bool {
        self.selects(&SpaceId::root(), SpaceNumber::default())
    }
}

impl std::fmt::Display for SpaceSelector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(number) => Selector::from(*number).fmt(f),
            Self::Id(id) => f.write_str(id.as_str()),
            Self::Previous => f.write_str(Self::PREVIOUS),
            Self::Current(current) => current.fmt(f),
        }
    }
}

impl std::str::FromStr for SpaceSelector {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        Self::parse(value)
    }
}

#[cfg(feature = "clap")]
impl clap::builder::ValueParserFactory for SpaceSelector {
    type Parser = fn(&str) -> Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

impl TryFrom<String> for SpaceSelector {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self> {
        anyhow::ensure!(!value.is_empty(), "a space is selected by its number or ID");
        Ok(Self::read(&value))
    }
}

/// A request carries a number as its digits, which a space's position
/// reads as that space's, so what the store keeps of a request, such as a
/// trigger's launch, reads the same.
impl From<SpaceSelector> for String {
    fn from(selector: SpaceSelector) -> Self {
        match selector {
            SpaceSelector::Number(number) => number.get().to_string(),
            other => other.to_string(),
        }
    }
}

impl From<&SpaceId> for SpaceSelector {
    fn from(id: &SpaceId) -> Self {
        Self::id(id)
    }
}

impl From<SpaceId> for SpaceSelector {
    fn from(id: SpaceId) -> Self {
        Self::Id(id)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PartialEq<str> for SpaceSelector {
    fn eq(&self, other: &str) -> bool {
        match self {
            Self::Number(number) => other.parse() == Ok(*number),
            Self::Id(id) => id == other,
            Self::Previous => other == Self::PREVIOUS,
            Self::Current(current) => other == current.to_string(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PartialEq<&str> for SpaceSelector {
    fn eq(&self, other: &&str) -> bool {
        <Self as PartialEq<str>>::eq(self, other)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PartialEq<String> for SpaceSelector {
    fn eq(&self, other: &String) -> bool {
        <Self as PartialEq<str>>::eq(self, other)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl From<&str> for SpaceSelector {
    fn from(value: &str) -> Self {
        Self::read(value)
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::ToSql for SpaceName {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::FromSql for SpaceName {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        Ok(Self(value.as_str()?.to_owned()))
    }
}

#[cfg(test)]
mod tests;
