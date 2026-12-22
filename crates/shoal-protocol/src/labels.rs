use crate::config::repo::ConfigLayer;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::Kind;
use std::collections::{BTreeMap, BTreeSet};

pub type Labels = BTreeSet<String>;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Query {
    Count,
    Suggest(std::time::Duration),
    Removable(Option<EditTarget>),
    Target(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditTarget {
    Repository(shoal_ids::repository_ids::RepositoryNumber),
    Worktree(shoal_ids::worktree_ids::WorktreeNumber),
    Machine(Option<shoal_ids::member_ids::MemberNumber>),
    Profile(String),
    Resource(String),
}

impl EditTarget {
    pub fn parse(word: &str) -> Option<Self> {
        if word == "m." {
            return Some(Self::Machine(None));
        }
        if let Some(name) = word.strip_prefix("profile.") {
            return Some(Self::Profile(name.to_owned()));
        }
        if let Some(name) = word.strip_prefix("resource.") {
            return Some(Self::Resource(name.to_owned()));
        }
        let (prefix, number) = word.split_at_checked(1)?;
        Some(match prefix {
            "r" => Self::Repository(number.parse().ok()?),
            "m" => Self::Machine(Some(number.parse().ok()?)),
            "w" => Self::Worktree(number.parse().ok()?),
            _ => return None,
        })
    }

    pub fn owner(&self) -> Owner {
        match self {
            Self::Machine(_) => Owner::Machine,
            Self::Repository(_) => Owner::Repository,
            Self::Worktree(_) => Owner::Worktree,
            Self::Profile(_) => Owner::Profile,
            Self::Resource(_) => Owner::Resource,
        }
    }

    pub fn selector(&self) -> String {
        match self {
            Self::Machine(None) => "m.".into(),
            Self::Machine(Some(n)) => format!("m{}", n.get()),
            Self::Repository(n) => format!("r{}", n.get()),
            Self::Worktree(n) => format!("w{n}"),
            Self::Profile(name) => format!("profile.{name}"),
            Self::Resource(name) => format!("resource.{name}"),
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Space,
    Worktree,
    Repository,
    Machine,
    Profile,
    Resource,
    Pr,
    Issue,
    Ci,
    Thread,
    Alert,
}

impl Owner {
    pub fn name(self) -> &'static str {
        match self {
            Owner::Space => "space",
            Owner::Worktree => "worktree",
            Owner::Repository => "repository",
            Owner::Machine => "machine",
            Owner::Profile => "profile",
            Owner::Resource => "resource",
            Owner::Issue => "issue",
            Owner::Pr => "PR",
            Owner::Ci => "CI",
            Owner::Alert => "alert",
            Owner::Thread => "thread",
        }
    }

    pub fn check(self, labels: &Labels) -> anyhow::Result<()> {
        for name in labels {
            anyhow::ensure!(
                !self.reserved(name),
                "{name:?} is a read-only label on a {}",
                self.name()
            );
        }
        Ok(())
    }

    pub fn reserved(self, name: &str) -> bool {
        let kind = match self {
            Self::Space => Kind::Space,
            Self::Worktree => return matches!(name, "clean" | "dirty" | "detached" | "replica"),
            Self::Repository => return name == "shared",
            Self::Machine => {
                if matches!(
                    name,
                    "linux"
                        | "macos"
                        | "arm64"
                        | "x86_64"
                        | "hub"
                        | "always-on"
                        | "intermittent"
                        | "paused"
                ) {
                    return true;
                }
                Kind::Machine
            }
            Self::Profile | Self::Resource => return false,
            Self::Pr => Kind::Pr,
            Self::Issue if name == "assigned" => return true,
            Self::Issue => Kind::Issue,
            Self::Ci => Kind::Ci,
            Self::Thread => Kind::Thread,
            Self::Alert => Kind::Alert,
        };
        kind.filters().iter().any(|filter| filter.name() == name)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    pub add: Labels,
    pub remove: Labels,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }

    pub fn check(&self, owner: Owner) -> anyhow::Result<()> {
        owner.check(&self.add)?;
        owner.check(&self.remove)
    }

    pub fn apply(&self, labels: &mut Labels) {
        labels.extend(self.add.iter().cloned());
        labels.retain(|label| !self.remove.contains(label));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    State,
    Record,
    Forge,
    Config(ConfigLayer),
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Sources(pub BTreeMap<String, Vec<Source>>);

impl Sources {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn platform(mut self) -> Self {
        self.insert(std::env::consts::OS, Source::State);
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            arch => arch,
        };
        self.insert(arch, Source::State);
        self
    }

    pub fn insert(&mut self, label: impl Into<String>, source: Source) {
        let sources = self.0.entry(label.into()).or_default();
        if !sources.contains(&source) {
            sources.push(source);
        }
    }

    pub fn extend(&mut self, labels: &Labels, source: Source) {
        for name in labels {
            self.insert(name, source);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Group {
    pub selector: String,
    pub kind: Owner,
    pub labels: Sources,
}

impl Group {
    pub fn new(selector: impl ToString, kind: Owner, labels: Sources) -> Self {
        Self {
            selector: selector.to_string(),
            kind,
            labels,
        }
    }

    pub fn state(&mut self, name: &str) {
        self.labels.insert(name, Source::State);
    }

    fn has_label(&self, name: &str) -> bool {
        self.labels
            .0
            .get(name)
            .is_some_and(|sources| !self.kind.reserved(name) || sources.contains(&Source::State))
    }

    pub fn matches(&self, conditions: &str) -> bool {
        shoal_selectors::Filters::labels_keep(conditions, |name| self.has_label(name))
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub entities: Vec<Group>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, BTreeMap<Owner, usize>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

impl Report {
    pub fn aggregate(&mut self) {
        self.counts.clear();
        let mut seen = BTreeSet::new();
        for entity in self.entities.drain(..) {
            if seen.insert((entity.kind, entity.selector)) {
                for label in entity.labels.0.into_keys() {
                    *self
                        .counts
                        .entry(label)
                        .or_default()
                        .entry(entity.kind)
                        .or_default() += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
