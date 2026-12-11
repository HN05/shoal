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
    pub(crate) managed: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) files: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) shadowed: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Current(Record),
    Previous(Previous),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Previous {
    skills: BTreeMap<String, serde::de::IgnoredAny>,
}

impl Record {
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
