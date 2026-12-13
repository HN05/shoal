use anyhow::Result;
use shoal_core::fsutil::off_runtime;
use std::{
    collections::HashMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone)]
struct File {
    size: u64,
    modified: SystemTime,
    allocated: u64,
}

#[derive(Default)]
pub(super) struct Listing(HashMap<PathBuf, File>);

impl Listing {
    pub async fn read(root: PathBuf, paths: Vec<String>) -> Result<Self> {
        off_runtime::run(move || {
            let mut listing = Self::default();
            for path in paths {
                super::super::ensure_no_symlink(&root, &path)?;
                listing.visit(&root, Path::new(&path))?;
            }
            Ok(listing)
        })
        .await
    }

    fn visit(&mut self, root: &Path, path: &Path) -> Result<()> {
        let full = root.join(path);
        let metadata = match full.symlink_metadata() {
            Ok(value) => value,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if metadata.is_dir() {
            for child in fs::read_dir(full)? {
                self.visit(root, &path.join(child?.file_name()))?;
            }
        } else {
            self.0.insert(
                path.into(),
                File {
                    size: metadata.len(),
                    modified: metadata.modified()?,
                    allocated: metadata.blocks() * 512,
                },
            );
        }
        Ok(())
    }

    pub fn bytes_beyond(&self, seed: &Self) -> u64 {
        self.0
            .iter()
            .filter(|(path, file)| {
                seed.0
                    .get(*path)
                    .is_none_or(|old| old.size != file.size || old.modified != file.modified)
            })
            .map(|(_, file)| file.allocated)
            .sum()
    }
}

#[cfg(test)]
mod tests;
