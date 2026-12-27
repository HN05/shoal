use super::{COMMON, Layout, TRASH};
use crate::shoal_dirs::remove_dir;
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, fs, io::ErrorKind, os::unix::fs::MetadataExt, path::Path};

pub struct Purge {
    pub(super) layout: Layout,
    pub(super) device: u64,
    pub(super) batches: BTreeMap<String, u64>,
}

impl Purge {
    /// Move the caches at `paths`, each its kind and name, into a new batch.
    pub(super) fn stage(&mut self, paths: Vec<&str>) -> Result<()> {
        let root = self.layout.root();
        let name = format!("{TRASH}/{}", uuid::Uuid::new_v4());
        let batch = root.join(&name);
        for kind in COMMON {
            fs::create_dir_all(batch.join(kind))?;
        }
        self.batches
            .insert(name, directory_inode(&batch, self.device)?);
        for path in paths {
            let cache = root.join(path);
            fs::rename(&cache, batch.join(path))
                .with_context(|| format!("move {} aside", cache.display()))?;
        }
        Ok(())
    }

    pub fn remove(self) -> Result<()> {
        self.layout.dir.ensure_own()?;
        let root = self.layout.root();
        let trash = root.join(TRASH);
        if !trash.try_exists()? {
            return Ok(());
        }
        directory_inode(&trash, self.device)?;
        for (name, inode) in self.batches {
            let batch = root.join(name);
            if batch.try_exists()? {
                ensure!(
                    directory_inode(&batch, self.device)? == inode,
                    "cache batch changed since preview"
                );
                remove_dir(&batch)?;
            }
        }
        match fs::remove_dir(trash) {
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
                ) =>
            {
                Ok(())
            }
            result => Ok(result?),
        }
    }
}

pub(super) fn directory_inode(path: &Path, device: u64) -> Result<u64> {
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_dir() && metadata.dev() == device,
        "cannot verify cache directory {}",
        path.display()
    );
    Ok(metadata.ino())
}
