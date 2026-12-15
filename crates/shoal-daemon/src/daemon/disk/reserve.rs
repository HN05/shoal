use super::{Disk, log};
use crate::fsutil::disk_space::available_bytes;
use rustix::fs::{FallocateFlags, fallocate};
use rustix::io::Errno;
use std::{
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const BYTES: u64 = 512 << 20;

#[derive(Clone)]
pub(crate) struct Reserve {
    path: PathBuf,
    bytes: u64,
    preallocate: fn(&File, u64) -> rustix::io::Result<()>,
    available: fn(&Path) -> io::Result<u64>,
}

impl Reserve {
    pub(crate) fn new(state: &Path) -> Self {
        Self {
            path: state.join("state.db.reserve"),
            bytes: BYTES,
            preallocate: |file, bytes| fallocate(file, FallocateFlags::empty(), 0, bytes),
            available: available_bytes,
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
        let state = self.path.parent().unwrap();
        let free = (self.available)(state)?;
        if !settings.enabled || free < settings.stop_free_bytes() {
            self.release()?;
            return Ok(!settings.enabled);
        }
        let cleanup = settings.cleanup_free_bytes();
        if !self.ensure(free, cleanup)? {
            return Ok(false);
        }
        Ok((self.available)(state)? >= cleanup)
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
        match (self.preallocate)(&file, self.bytes) {
            Ok(()) if self.sync_and_check(&file)? => return Ok(()),
            Ok(()) | Err(Errno::OPNOTSUPP | Errno::NOSYS) => {}
            Err(error) => return Err(error.into()),
        }
        self.write_reserve(&file)?;
        if !self.sync_and_check(&file)? {
            return Err(io::Error::other(
                "filesystem did not allocate the full store reserve",
            ));
        }
        Ok(())
    }

    fn sync_and_check(&self, file: &File) -> io::Result<bool> {
        file.sync_all()?;
        Ok(self.allocated(&Self::linked_metadata(file)?))
    }

    fn linked_metadata(file: &File) -> io::Result<fs::Metadata> {
        let metadata = file.metadata()?;
        if metadata.nlink() == 0 {
            return Err(io::Error::other("reserve released during allocation"));
        }
        Ok(metadata)
    }

    fn write_reserve(&self, mut file: &File) -> io::Result<()> {
        let mut data = File::open("/dev/urandom")?;
        let mut remaining = self.bytes;
        while remaining > 0 {
            Self::linked_metadata(file)?;
            let chunk = remaining.min(1 << 20);
            let written = io::copy(&mut (&mut data).take(chunk), &mut file)?;
            if written < chunk {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            remaining -= written;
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
