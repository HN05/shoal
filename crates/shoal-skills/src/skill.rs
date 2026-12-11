use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

use anyhow::{Result, ensure};

pub(crate) const SKILL_FILE: &str = "SKILL.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Skill {
    pub(crate) name: String,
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

    pub(crate) fn extra_files(&self) -> BTreeSet<String> {
        (self.files.keys())
            .filter(|path| *path != SKILL_FILE)
            .cloned()
            .collect()
    }
}

/// A pass writes and removes what `path` names, so it must stay inside the
/// folder.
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
