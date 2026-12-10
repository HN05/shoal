//! The set of mode names is open, so any name loads, and resolving it
//! against config decides whether a mode of that name exists.
use std::borrow::Cow;

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct ModeName(Cow<'static, str>);

impl ModeName {
    pub const DEFAULT: Self = Self::built_in("worker");
    pub const CHAT: Self = Self::built_in("chat");
    pub const PLAN: Self = Self::built_in("plan");
    pub const COORDINATE: Self = Self::built_in("coordinate");
    pub const ORCHESTRATE: Self = Self::built_in("orchestrate");
    pub const REVIEW: Self = Self::built_in("review");
    pub const AUDIT: Self = Self::built_in("audit");
    pub const SETUP: Self = Self::built_in("setup");
    pub const CONFIGURE: Self = Self::built_in("configure");
    pub const ROOT: Self = Self::built_in("root");
    pub const SYSTEM: Self = Self::built_in("system");

    pub fn of_built_in(space: &shoal_ids::space_ids::SpaceId) -> Option<Self> {
        match space.as_str() {
            shoal_ids::space_ids::SpaceId::ROOT => Some(Self::ROOT),
            shoal_ids::space_ids::SpaceId::SYSTEM => Some(Self::SYSTEM),
            _ => None,
        }
    }

    /// Whether a start that leaves its mode open offers the mode `name` to
    /// pick. A reviewer starts for the review its start names, so no start
    /// offers its mode.
    pub fn offered_to_pick(name: &str) -> bool {
        name != Self::REVIEW.as_str()
    }

    pub fn is_built_in_space_mode(&self) -> bool {
        *self == Self::ROOT || *self == Self::SYSTEM
    }

    const fn built_in(name: &'static str) -> Self {
        Self(Cow::Borrowed(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ModeName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for ModeName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ModeName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<String> for ModeName {
    fn from(name: String) -> Self {
        Self(Cow::Owned(name))
    }
}

impl From<&str> for ModeName {
    fn from(name: &str) -> Self {
        Self(Cow::Owned(name.to_owned()))
    }
}

impl std::str::FromStr for ModeName {
    type Err = std::convert::Infallible;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Ok(name.into())
    }
}

impl From<ModeName> for String {
    fn from(name: ModeName) -> Self {
        name.0.into_owned()
    }
}

impl From<ModeName> for std::ffi::OsString {
    fn from(name: ModeName) -> Self {
        name.0.into_owned().into()
    }
}

impl PartialEq<str> for ModeName {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for ModeName {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::ToSql for ModeName {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.as_str().to_sql()
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::FromSql for ModeName {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        String::column_result(value).map(Self::from)
    }
}
