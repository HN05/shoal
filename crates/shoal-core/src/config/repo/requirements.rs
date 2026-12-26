//! What the consumers of named caches, such as commands and new worktrees,
//! say of the caches they use.
use std::{collections::BTreeMap, fmt, str::FromStr, time::Duration};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::Cache;
use crate::span::Span;

/// A cache a consumer names, with how long it waits for useful warming where
/// it says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RequirementForm", into = "RequirementForm")]
pub struct CacheRequirement {
    pub name: String,
    pub patience: Option<Patience>,
}

/// How long a consumer waits for a warming that would bring it outputs no
/// completed warming has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patience {
    Always,
    Never,
    For(Span),
}

/// A requirement with its patience, the consumer's default where it names
/// none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeededCache {
    pub name: String,
    pub patience: Patience,
}

impl CacheRequirement {
    pub fn or_patience(&self, default: Patience) -> NeededCache {
        NeededCache {
            name: self.name.clone(),
            patience: self.patience.unwrap_or(default),
        }
    }
}

impl From<&str> for CacheRequirement {
    fn from(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            patience: None,
        }
    }
}

impl Patience {
    /// A new worktree starts from its caches once, so it waits for them.
    pub const OF_PREPARATION: Self = Self::Always;
    /// A warming that starts before one it needs runs again after it.
    pub const OF_WARMINGS: Self = Self::Always;
    /// Commands and CI jobs run now and rebuild what is missing.
    pub const OF_RUNS: Self = Self::Never;

    /// The longest wait, none where it has no limit.
    pub fn limit(self) -> Option<Duration> {
        match self {
            Self::Always => None,
            Self::Never => Some(Duration::ZERO),
            Self::For(span) => Some(span.duration()),
        }
    }
}

impl fmt::Display for Patience {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Always => f.write_str("always"),
            Self::Never => f.write_str("never"),
            Self::For(span) => span.fmt(f),
        }
    }
}

impl FromStr for Patience {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        Ok(match text {
            "always" => Self::Always,
            "never" => Self::Never,
            _ => match text.parse() {
                Ok(span) => Self::For(span),
                Err(error) => bail!(
                    "patience is \"always\", \"never\" or a length of time such as \"30s\": {error:#}"
                ),
            },
        })
    }
}

impl Serialize for Patience {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Patience {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// How the config file writes a requirement.
#[derive(Serialize, Deserialize)]
#[serde(
    untagged,
    expecting = "a cache name, or a table with name and patience, which is \"always\", \"never\" or a length of time such as \"30s\""
)]
enum RequirementForm {
    Name(String),
    Table(RequirementTable),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequirementTable {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    patience: Option<Patience>,
}

impl From<RequirementForm> for CacheRequirement {
    fn from(form: RequirementForm) -> Self {
        match form {
            RequirementForm::Name(name) => Self {
                name,
                patience: None,
            },
            RequirementForm::Table(RequirementTable { name, patience }) => Self { name, patience },
        }
    }
}

impl From<CacheRequirement> for RequirementForm {
    fn from(CacheRequirement { name, patience }: CacheRequirement) -> Self {
        match patience {
            None => Self::Name(name),
            Some(_) => Self::Table(RequirementTable { name, patience }),
        }
    }
}

/// Refuses requirements that name a cache twice, whose patience would then be
/// ambiguous.
pub(crate) fn validate_requirements(requirements: &[CacheRequirement]) -> Result<()> {
    for (index, requirement) in requirements.iter().enumerate() {
        let name = &requirement.name;
        ensure!(
            !requirements[..index]
                .iter()
                .any(|earlier| earlier.name == *name),
            "caches names {name} twice"
        );
    }
    Ok(())
}

/// Refuses requirements of `consumer` that name no cache of `caches`.
pub(super) fn ensure_defined(
    caches: &BTreeMap<String, Cache>,
    consumer: &str,
    requirements: &[CacheRequirement],
) -> Result<()> {
    for CacheRequirement { name, .. } in requirements {
        ensure!(
            caches.contains_key(name),
            "{consumer} names {name}, which no [caches.{name}] defines"
        );
    }
    Ok(())
}

/// Refuses warmings that need each other, which could never all start.
pub(super) fn ensure_acyclic(caches: &BTreeMap<String, Cache>) -> Result<()> {
    let needs = |name: &str| caches.get(name).map_or(&[][..], Cache::warm_requirements);
    let mut settled: Vec<&str> = Vec::new();
    for start in caches.keys() {
        // The caches from `start` to the one whose requirements are walked,
        // each with those left to walk.
        let mut path = vec![(start.as_str(), needs(start).iter())];
        while let Some((_, left)) = path.last_mut() {
            let Some(next) = left.next() else {
                settled.extend(path.pop().map(|(name, _)| name));
                continue;
            };
            let next = next.name.as_str();
            if let Some(at) = path.iter().position(|(name, _)| *name == next) {
                let mut cycle: Vec<&str> = path[at..].iter().map(|(name, _)| *name).collect();
                cycle.push(next);
                bail!(
                    "the warmings of caches need each other: {}",
                    cycle.join(" needs ")
                );
            }
            if !settled.contains(&next) {
                path.push((next, needs(next).iter()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
