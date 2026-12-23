//! What the files behind a repository's config layers hold, unparsed. A
//! reader that keeps the layers it parsed compares contents to tell whether
//! they still stand, where modification times could miss an edit.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use super::{LOCAL_DIR, load::WORKTREE_FILES, local_config_path, shared_config_path};
use crate::{config::modes, fsutil::read_optional};

/// The text of each file, none for a config file that does not exist.
#[derive(Debug, PartialEq, Eq)]
pub struct Contents(BTreeMap<PathBuf, Option<String>>);

impl Contents {
    /// Every file that [`super::read`] of `worktree` reads, with those that
    /// [`super::read_shared`] and [`super::read_local`] read of the
    /// repository directory `local`.
    pub fn read(worktree: &Path, local: Option<&Path>) -> Result<Self> {
        let mut paths: Vec<PathBuf> = WORKTREE_FILES.map(|name| worktree.join(name)).into();
        let mut templates = vec![worktree.to_owned(), worktree.join(LOCAL_DIR)];
        if let Some(local) = local {
            paths.extend([shared_config_path(local), local_config_path(local)]);
            templates.push(local.join(LOCAL_DIR));
        }
        paths.extend(modes::template_files(&templates)?);
        let texts = paths.into_iter().map(|path| {
            let text = read_optional(&path).with_context(|| format!("read {}", path.display()))?;
            Ok((path, text))
        });
        texts.collect::<Result<_>>().map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_change_with_every_file_the_layers_read() {
        let directory = tempfile::tempdir().unwrap();
        let (worktree, local) = (directory.path().join("tree"), directory.path().join("dir"));
        let read = || Contents::read(&worktree, Some(&local)).unwrap();
        let mut earlier = read();
        assert_eq!(earlier, read());
        for file in [
            worktree.join(".shoal.toml"),
            worktree.join(".shoal/config.toml"),
            worktree.join("modes/a.md"),
            worktree.join(".shoal/modes/b.md"),
            worktree.join("rules/c.md"),
            local.join(".shoal/shared.toml"),
            local.join(".shoal/config.toml"),
            local.join(".shoal/modes/d.md"),
            local.join(".shoal/rules/e.md"),
        ] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            for text in ["", "one", "two"] {
                std::fs::write(&file, text).unwrap();
                let now = read();
                assert_ne!(earlier, now, "{} {text:?}", file.display());
                assert_eq!(now, read());
                earlier = now;
            }
        }
        std::fs::remove_file(worktree.join("modes/a.md")).unwrap();
        assert_ne!(earlier, read());
    }

    #[test]
    fn a_file_that_cannot_be_read_gives_no_contents() {
        let worktree = tempfile::tempdir().unwrap();
        std::fs::create_dir(worktree.path().join(".shoal.toml")).unwrap();
        assert!(Contents::read(worktree.path(), None).is_err());
    }
}
