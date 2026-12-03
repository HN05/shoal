//! The record in each skill directory of the skills Shoal manages there,
//! which tells them from the user's local skills.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use shoal_core::fsutil::{
    self,
    atomic::{Permissions, ReplaceOptions},
};

/// A dotfile beside the skills, which AI tools do not load as a skill.
const FILE: &str = ".shoal-skills.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    /// The skills Shoal manages here, which it replaces whatever they hold.
    pub(crate) managed: BTreeSet<String>,
    /// The files besides `SKILL.md` that Shoal wrote for each managed
    /// skill, which it removes once the skill drops them or goes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) files: BTreeMap<String, BTreeSet<String>>,
    /// Skills Shoal installs whose name a local skill here holds, which Shoal
    /// alerted about once.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) shadowed: BTreeSet<String>,
}

/// The record as this release reads it: its own shape, or the one releases
/// before the daemon installed skills wrote.
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Current(Record),
    Previous(Previous),
}

/// What `shoal skill install` recorded: each skill it installed, or kept
/// as the user changed it. Shoal manages every one of them now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Previous {
    skills: BTreeMap<String, serde::de::IgnoredAny>,
}

impl Record {
    /// `None` when Shoal has recorded nothing in `directory`.
    pub(crate) fn load(directory: &Path) -> Result<Option<Self>> {
        let path = directory.join(FILE);
        let Some(text) =
            fsutil::read_optional(&path).with_context(|| format!("read {}", path.display()))?
        else {
            return Ok(None);
        };
        Self::parse(&text)
            .map(Some)
            .with_context(|| format!("parse {}; remove it to start over", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let record = match serde_json::from_str(text)? {
            Stored::Current(record) => record,
            Stored::Previous(previous) => Self {
                managed: previous.skills.into_keys().collect(),
                ..Self::default()
            },
        };
        // Names and files become paths that a pass replaces or removes.
        for name in (record.managed.iter())
            .chain(&record.shadowed)
            .chain(record.files.keys())
        {
            shoal_protocol::validate::name("skill", name)?;
        }
        for path in record.files.values().flatten() {
            crate::skill::check_file_path(path)?;
        }
        Ok(record)
    }

    pub(crate) fn save(&self, directory: &Path) -> Result<()> {
        let path = directory.join(FILE);
        fsutil::atomic::replace_atomically(
            &path,
            &serde_json::to_vec_pretty(self)?,
            ReplaceOptions {
                permissions: Permissions::Mode(0o644),
                sync: false,
            },
        )
        .with_context(|| format!("write {}", path.display()))
    }
}

#[cfg(test)]
mod tests;
