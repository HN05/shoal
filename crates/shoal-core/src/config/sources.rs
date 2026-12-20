use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;

use crate::validate;

pub type Sources = BTreeMap<String, Source>;

/// A source as the config files write it, this machine's own over the
/// shared config's, key by key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Source {
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fetch_minutes: Option<u64>,
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    skills: Option<SkillsTable>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<InstructionsTable>,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            url: None,
            path: None,
            branch: None,
            fetch_minutes: None,
            enabled: true,
            skills: None,
            instructions: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct SkillsTable {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skills: Option<BTreeSet<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct InstructionsTable {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnabledSource {
    pub name: String,
    pub location: Location,
    pub skills: Option<SkillsKind>,
    pub instructions: Option<InstructionsKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A Git repository the daemon clones and fetches every `fetch_every`;
    /// the remote's default branch without `branch`.
    Git {
        url: String,
        branch: Option<BranchName>,
        fetch_every: Duration,
    },
    Directory(PathBuf),
}

/// Shows a URL without its user and password, since the instruction files
/// that name the location reach every session's model provider.
impl std::fmt::Display for Location {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Git { url, .. } => formatter.write_str(&without_userinfo(url)),
            Self::Directory(path) => write!(formatter, "{}", path.display()),
        }
    }
}

fn without_userinfo(url: &str) -> std::borrow::Cow<'_, str> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.into();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    match authority.rsplit_once('@') {
        Some((_, host)) => format!("{scheme}://{host}{path}").into(),
        None => url.into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillsKind {
    pub path: PathBuf,
    /// The skills to take; every skill found without it.
    pub only: Option<BTreeSet<String>>,
}

/// The directory of a source that holds its instruction files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionsKind {
    pub path: PathBuf,
}

/// `[machine.skills]`: what `shoal skill add` and `rm` write to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkillSettings {
    /// The source they write to where several supply skills.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_source: Option<String>,
}

impl SkillSettings {
    pub fn validate(&self, sources: &Sources) -> Result<()> {
        if let Some(name) = &self.default_source {
            ensure!(
                sources
                    .get(name)
                    .is_some_and(|source| source.skills.is_some()),
                "machine.skills.default_source {name:?} names no source with a skills table"
            );
        }
        Ok(())
    }
}

const DEFAULT_FETCH_MINUTES: u64 = 10;

pub fn enabled(sources: &Sources, home: &Path) -> Result<Vec<EnabledSource>> {
    let mut enabled = Vec::new();
    for (name, source) in sources {
        crate::config_error::at(
            &["machine", "sources", name],
            validate::name("source", name),
        )?;
        if source.enabled {
            let checked = source.check(name, home).with_context(|| {
                crate::config_error::context(&format!("machine.sources.{name}"))
            })?;
            enabled.push(checked);
        }
    }
    Ok(enabled)
}

impl Source {
    fn check(&self, name: &str, home: &Path) -> Result<EnabledSource> {
        let location = self.location(home)?;
        let skills = self.skills.as_ref().map(SkillsTable::check).transpose()?;
        let instructions = (self.instructions.as_ref())
            .map(InstructionsTable::check)
            .transpose()?;
        // Each kind a source supplies is a table of its own, so a source
        // without one would install nothing it was asked for.
        ensure!(
            skills.is_some() || instructions.is_some(),
            "a source needs a table for each kind of content it supplies, such as [machine.sources.{name}.skills]"
        );
        Ok(EnabledSource {
            name: name.to_owned(),
            location,
            skills,
            instructions,
        })
    }

    fn location(&self, home: &Path) -> Result<Location> {
        match (&self.url, &self.path) {
            (Some(url), None) => Ok(Location::Git {
                url: url_value(url)?,
                branch: self.branch.as_deref().map(branch_value).transpose()?,
                fetch_every: fetch_every(self.fetch_minutes)?,
            }),
            (None, Some(path)) => {
                ensure!(
                    self.branch.is_none() && self.fetch_minutes.is_none(),
                    "branch and fetch_minutes apply only to a source with a url"
                );
                Ok(Location::Directory(directory_value(path, home)?))
            }
            (Some(_), Some(_)) => bail!("a source has a url or a path, not both"),
            (None, None) => bail!("a source needs a url or a path"),
        }
    }
}

impl SkillsTable {
    fn check(&self) -> Result<SkillsKind> {
        let path = relative_path("skills", self.path.as_deref())?;
        for name in self.skills.iter().flatten() {
            validate::name("skill", name)?;
        }
        Ok(SkillsKind {
            path,
            only: self.skills.clone(),
        })
    }
}

impl InstructionsTable {
    fn check(&self) -> Result<InstructionsKind> {
        let path = relative_path("instructions", self.path.as_deref())?;
        Ok(InstructionsKind { path })
    }
}

fn relative_path(kind: &str, path: Option<&Path>) -> Result<PathBuf> {
    let path = path.map(Path::to_owned).unwrap_or_default();
    ensure!(
        path.components()
            .all(|part| matches!(part, Component::Normal(_))),
        "{kind}.path {} must be relative to the source, without ..",
        path.display()
    );
    Ok(path)
}

fn url_value(url: &str) -> Result<String> {
    // Git would read a URL that starts with `-` as an option.
    ensure!(
        !url.is_empty() && !url.starts_with('-'),
        "url {url:?} is not a Git URL"
    );
    Ok(url.to_owned())
}

fn branch_value(branch: &str) -> Result<BranchName> {
    ensure!(branch != "HEAD", "branch must name a branch, not HEAD");
    shoal_refs::check_branch_name(branch)?;
    Ok(BranchName::from(branch))
}

fn fetch_every(minutes: Option<u64>) -> Result<Duration> {
    let minutes = minutes.unwrap_or(DEFAULT_FETCH_MINUTES);
    ensure!(minutes >= 1, "fetch_minutes must be at least 1");
    Ok(Duration::from_secs(minutes.saturating_mul(60)))
}

fn directory_value(path: &Path, home: &Path) -> Result<PathBuf> {
    let expanded = crate::fsutil::home::expand_home(path, home);
    ensure!(
        expanded.is_absolute(),
        "path {} must be absolute or start with ~/",
        path.display()
    );
    Ok(expanded)
}

#[cfg(test)]
mod tests;
