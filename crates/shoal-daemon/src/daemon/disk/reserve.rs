use super::{Disk, log};
use crate::fsutil::disk_space::available_bytes;
use rustix::fs::{FallocateFlags, fallocate};
use std::{
    fs::{self, File},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const BYTES: u64 = 512 << 20;

pub(crate) struct Reserve {
    path: PathBuf,
    bytes: u64,
}

impl Reserve {
    pub(crate) fn new(state: &Path) -> Self {
        Self {
            path: state.join("state.db.reserve"),
            bytes: BYTES,
        }
    }

    pub(crate) fn make_startup_room(&self, state: &Path) {
        if available_bytes(state).is_ok_and(|free| free < self.bytes) {
            self.release_or_log();
        }
    }

    pub(crate) fn ready(&self, settings: &Disk) -> bool {
        self.maintain(settings).unwrap_or_else(|error| {
            log!("cannot maintain {}: {error}", self.path.display());
            false
        })
    }

    fn maintain(&self, settings: &Disk) -> io::Result<bool> {
        let free = available_bytes(self.path.parent().unwrap())?;
        if !settings.enabled || free < settings.stop_free_bytes() {
            self.release()?;
            return Ok(!settings.enabled);
        }
        self.ensure(free, settings.cleanup_free_bytes())
    }

    fn ensure(&self, free: u64, cleanup: u64) -> io::Result<bool> {
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if !metadata.is_file() => {
                return Err(io::Error::other("invalid reserve file"));
            }
            Ok(metadata) if self.allocated(&metadata) => return Ok(true),
            Ok(_) => self.release()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if free.saturating_sub(cleanup) <= self.bytes {
            return Ok(false);
        }
        let file = File::create_new(&self.path)?;
        self.allocate(file).inspect_err(|_| self.release_or_log())?;
        Ok(true)
    }

    fn allocated(&self, metadata: &fs::Metadata) -> bool {
        metadata.len() == self.bytes && metadata.blocks() * 512 >= self.bytes
    }

    fn allocate(&self, file: File) -> io::Result<()> {
        fallocate(&file, FallocateFlags::empty(), 0, self.bytes)?;
        file.sync_all()?;
        if !self.allocated(&file.metadata()?) {
            return Err(io::Error::other(
                "filesystem did not allocate the full store reserve",
            ));
        }
        Ok(())
    }

    fn release(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub(super) fn release_or_log(&self) {
        if let Err(error) = self.release() {
            log!("cannot release {}: {error}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests;
