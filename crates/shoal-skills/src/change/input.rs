//! The skill that `shoal skill add` reads from a path: a Markdown file,
//! which becomes its `SKILL.md`, or a folder that holds one.
use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result, bail, ensure};

use super::frontmatter::{self, Fields};
use crate::skill::{File, SKILL_FILE, Skill};

/// The skill at `path`, named and described by its frontmatter, else by
/// `name` and `description`, which Shoal then writes into it, with the
/// files as read, before it wrote them.
pub(crate) fn read(
    path: &Path,
    name: Option<&str>,
    description: Option<&str>,
) -> Result<(Skill, BTreeMap<String, File>)> {
    let metadata = fs::metadata(path).with_context(|| format!("read {}", path.display()))?;
    let (stem, mut files) = if metadata.is_dir() {
        let files = crate::read::files(path).with_context(|| format!("read {}", path.display()))?;
        ensure!(
            files.contains_key(SKILL_FILE),
            "{} holds no {SKILL_FILE}",
            path.display()
        );
        (file_name(path)?.to_owned(), files)
    } else {
        let contents = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let file = File {
            contents,
            executable: false,
        };
        let name = file_name(path)?;
        let stem = name.strip_suffix(".md").unwrap_or(name).to_owned();
        (stem, BTreeMap::from([(SKILL_FILE.to_owned(), file)]))
    };
    let read = files.clone();
    let skill_file = files.get_mut(SKILL_FILE).expect("checked above");
    let text = std::str::from_utf8(&skill_file.contents)
        .with_context(|| format!("{SKILL_FILE} of {} is no UTF-8 text", path.display()))?;
    let (name, text) = named(&stem, text, name, description)?;
    skill_file.contents = text.into_bytes();
    Ok((Skill { name, files }, read))
}

fn file_name(path: &Path) -> Result<&str> {
    (path.file_name().and_then(|name| name.to_str()))
        .with_context(|| format!("{} has no name Shoal can read", path.display()))
}

/// The skill's name and its `SKILL.md` text, `text` with the fields its
/// frontmatter lacks written in: the name from the frontmatter, else
/// `name`, else `stem`, the file or folder name; the description from the
/// frontmatter, else `description`.
fn named(
    stem: &str,
    text: &str,
    name: Option<&str>,
    description: Option<&str>,
) -> Result<(String, String)> {
    let stated = frontmatter::fields(text);
    let mut missing = Fields::default();
    let resolved = match (&stated.name, name) {
        (Some(stated), Some(given)) if stated != given => {
            bail!("the frontmatter names the skill {stated}, not {given}")
        }
        (Some(stated), _) => stated.clone(),
        (None, given) => {
            let name = given.unwrap_or(stem).to_owned();
            missing.name = Some(name.clone());
            name
        }
    };
    shoal_protocol::validate::name("skill", &resolved)?;
    ensure!(
        !shoal_core::skills::BUILT_IN
            .iter()
            .any(|skill| skill.name == resolved),
        "{resolved} is a skill built into Shoal, which a source's skill never replaces"
    );
    match (&stated.description, description) {
        (Some(_), Some(_)) => bail!("the frontmatter has a description already"),
        (Some(_), None) => {}
        (None, Some(given)) => missing.description = Some(given.to_owned()),
        (None, None) => bail!(
            "agents need a skill's description, and its frontmatter has none: pass --description"
        ),
    }
    Ok((resolved, frontmatter::with_fields(text, &missing)))
}

#[cfg(test)]
mod tests;
