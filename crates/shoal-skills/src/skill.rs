//! A skill as Shoal installs it: a folder of files under the skill's name.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

use anyhow::{Result, ensure};

/// The file that makes a folder a skill.
pub(crate) const SKILL_FILE: &str = "SKILL.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Skill {
    pub(crate) name: String,
    /// Each file by its path in the folder, `/`-separated; `SKILL.md`
    /// among them.
    pub(crate) files: BTreeMap<String, File>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) contents: Vec<u8>,
    pub(crate) executable: bool,
}

impl Skill {
    pub(crate) fn built_in(skill: &shoal_core::skills::Skill) -> Self {
        let file = File {
            contents: skill.contents.as_bytes().to_vec(),
            executable: false,
        };
        Self {
            name: skill.name.to_owned(),
            files: BTreeMap::from([(SKILL_FILE.to_owned(), file)]),
        }
    }

    /// Its files besides `SKILL.md`, which the record lists so a later
    /// pass can remove those the skill drops.
    pub(crate) fn extra_files(&self) -> BTreeSet<String> {
        (self.files.keys())
            .filter(|path| *path != SKILL_FILE)
            .cloned()
            .collect()
    }
}

/// Check that `path`, a file's path in a skill's folder, stays inside it:
/// a pass writes and removes what it names.
pub(crate) fn check_file_path(path: &str) -> Result<()> {
    let components = Path::new(path).components();
    ensure!(
        !path.is_empty()
            && !path.contains('\\')
            && components
                .into_iter()
                .all(|part| matches!(part, Component::Normal(_))),
        "{path:?} is not a path inside a skill's folder"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
