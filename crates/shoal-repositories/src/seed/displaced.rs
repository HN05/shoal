use super::{Layout, ensure_no_symlink, install::ChangeTime};
use anyhow::{Result, ensure};
use shoal_core::fsutil::{
    off_runtime,
    subvolume::{self, Btrfs, Subvolumes},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(super) struct Staging(PathBuf);

impl Staging {
    pub fn of(layout: &Layout) -> Self {
        Self(layout.root().join("reset"))
    }

    pub fn leftover(layout: &Layout, device: u64) -> Result<Option<Self>> {
        use std::os::unix::fs::MetadataExt;

        let staging = Self::of(layout);
        match staging.0.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Ok(metadata) if metadata.dev() != device => return Ok(None),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        layout.ensure_owned()?;
        Ok(Some(staging))
    }

    pub async fn purge(&self) -> Result<()> {
        let staging = self.clone();
        off_runtime::run(move || staging.remove(&Btrfs)).await
    }

    fn remove(&self, volumes: &impl Subvolumes) -> Result<()> {
        match self.0.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            metadata => ensure!(
                metadata?.is_dir(),
                "invalid staging directory {}",
                self.0.display()
            ),
        }
        let paths: Vec<String> = match fs::read(self.0.join("paths.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        for dir in ["old", "new"] {
            subvolume::remove_tree(volumes, &self.0.join(dir), &paths)?;
        }
        subvolume::remove_tree(volumes, &self.private(), &[])?;
        Ok(subvolume::remove_tree(volumes, &self.0, &[])?)
    }

    pub fn prepare(&self, paths: &[String]) -> Result<PathBuf> {
        fs::create_dir(&self.0)?;
        fs::write(self.0.join("paths.tmp"), serde_json::to_vec(paths)?)?;
        fs::rename(self.0.join("paths.tmp"), self.0.join("paths.json"))?;
        let new = self.0.join("new");
        fs::create_dir(&new)?;
        Ok(new)
    }

    /// The current time, by the clock that stamps files.
    pub fn now(&self) -> Result<ChangeTime> {
        let stamp = self.0.join("stamp");
        fs::write(&stamp, "now")?;
        Ok(ChangeTime::of(&stamp.symlink_metadata()?))
    }

    /// Where it stages the output `path`.
    pub fn output(&self, path: &str) -> PathBuf {
        self.0.join("new").join(path)
    }

    /// Where it stages the private directory.
    pub fn private(&self) -> PathBuf {
        self.0.join("private")
    }

    pub fn swap(&self, root: &Path, paths: &[String]) -> Result<()> {
        for path in paths {
            ensure_no_symlink(root, path)?;
            let new = self.output(path);
            let metadata = new.symlink_metadata()?;
            ensure!(
                metadata.is_dir() || metadata.is_file(),
                "invalid staged seed output {path}"
            );
        }
        for path in paths {
            self.move_aside(root, path)?;
            fs::rename(self.output(path), root.join(path))?;
        }
        Ok(())
    }

    pub fn move_aside(&self, root: &Path, path: &str) -> Result<()> {
        let current = root.join(path);
        let old = self.0.join("old").join(path);
        fs::create_dir_all(old.parent().unwrap())?;
        fs::create_dir_all(current.parent().unwrap())?;
        match fs::rename(current, old) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => Ok(result?),
        }
    }
}

#[cfg(test)]
mod tests;
