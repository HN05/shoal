//! A mode's name: one of Shoal's built-in modes or one config defines. The
//! set is open, so any name loads, and resolving it against config decides
//! whether a mode of that name exists.
use std::borrow::Cow;

/// The name of a mode, as config, records and the protocol spell it.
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
    /// The mode `shoal start` uses without `--mode`.
    pub const DEFAULT: Self = Self::built_in("worker");
    /// The mode a chat starts in without `--mode`.
    pub const CHAT: Self = Self::built_in("chat");
    /// The mode whose `--issue` without a value offers the issues that need
    /// a plan.
    pub const PLAN: Self = Self::built_in("plan");
    /// The mode of a chat that carries out an issue through agents for its
    /// sub-issues.
    pub const COORDINATE: Self = Self::built_in("coordinate");
    /// The mode of a chat without a repository that manages every space.
    pub const ORCHESTRATE: Self = Self::built_in("orchestrate");
    /// The mode of a reviewer: an agent that reviews the work of the space
    /// above it, in a workspace at the commit it reviews, which
    /// `shoal review request` starts or wakes.
    pub const REVIEW: Self = Self::built_in("review");
    /// The mode of an auditor, which reads the code at a commit and opens
    /// issues for what it finds.
    pub const AUDIT: Self = Self::built_in("audit");
    /// The mode in which an agent writes Shoal's config, which `shoal repo
    /// setup` and `shoal config setup` start. It adds instructions of its own
    /// to the rules of the base mode `shoal-core`'s `setup_base` picks.
    pub const SETUP: Self = Self::built_in("setup");
    /// The mode of space 0, the root of the space tree, which stands for the
    /// user. It holds every permission at `direct`, and no agent starts in
    /// it.
    pub const ROOT: Self = Self::built_in("root");
    /// The mode of the system space, which holds the work the machine
    /// starts by itself. It holds every permission at `deny`, and no agent
    /// starts in it.
    pub const SYSTEM: Self = Self::built_in("system");

    /// The mode of the built-in space `space`; none for any other space.
    pub fn of_built_in(space: &shoal_ids::space_ids::SpaceId) -> Option<Self> {
        match space.as_str() {
            shoal_ids::space_ids::SpaceId::ROOT => Some(Self::ROOT),
            shoal_ids::space_ids::SpaceId::SYSTEM => Some(Self::SYSTEM),
            _ => None,
        }
    }

    /// Whether it is a built-in space's mode, which config cannot change
    /// and no agent starts in.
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
