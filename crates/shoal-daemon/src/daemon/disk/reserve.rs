use super::{Disk, log};
use rustix::fs::{FallocateFlags, fallocate};
use rustix::io::Errno;
use shoal_core::host_readings::HostReadings;
use std::{
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::time::Instant;

const BYTES: u64 = 512 << 20;
/// A fixed host's free space is not the disk's, so its reserve holds little.
const FIXED_HOST_BYTES: u64 = 4 << 10;

/// ZFS has counted a reserve's blocks seconds after `fsync` returned.
const BLOCK_COUNT_DEADLINE: Duration = Duration::from_secs(300);

#[derive(Clone)]
pub(crate) struct Reserve {
    path: PathBuf,
    bytes: u64,
    preallocate: fn(&File, u64) -> rustix::io::Result<()>,
    host: HostReadings,
    allocated_bytes: Arc<dyn Fn(&fs::Metadata) -> u64 + Send + Sync>,
    written: Arc<Mutex<Option<Written>>>,
}

/// A reserve this daemon wrote in full and synced, whose block count may
/// still lag behind its data.
#[derive(Clone, Copy)]
struct Written {
    device: u64,
    inode: u64,
    synced: Instant,
}

impl Written {
    fn of(metadata: &fs::Metadata, synced: Instant) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            synced,
        }
    }

    fn describes(&self, metadata: &fs::Metadata) -> bool {
        (self.device, self.inode) == (metadata.dev(), metadata.ino())
    }
}

/// The bytes the filesystem counts as allocated to a file, which may lag
/// behind its data.
fn counted_bytes(metadata: &fs::Metadata) -> u64 {
    metadata.blocks() * 512
}

enum Verdict {
    Allocated,
    Pending(Written),
    Unallocated,
    Underallocated,
}

impl Reserve {
    /// On a fixed host, a file's length counts as allocated.
    pub(crate) fn new(state: &Path, host: HostReadings) -> Self {
        let allocated_bytes: fn(&fs::Metadata) -> u64 =
            host.read(|| counted_bytes as _, fs::Metadata::len);
        Self {
            path: state.join("state.db.reserve"),
            bytes: host.read(|| BYTES, FIXED_HOST_BYTES),
            preallocate: |file, bytes| fallocate(file, FallocateFlags::empty(), 0, bytes),
            host,
            allocated_bytes: Arc::new(allocated_bytes),
            written: Arc::default(),
        }
    }

    pub(crate) fn make_startup_room(&self, state: &Path) {
        if self
            .host
            .available_bytes(state)
            .is_ok_and(|free| free < self.bytes)
        {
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
        let free = self.host.available_bytes(state)?;
        if !settings.enabled || free < settings.stop_free_bytes() {
            self.release()?;
            return Ok(!settings.enabled);
        }
        let cleanup = settings.cleanup_free_bytes();
        if !self.ensure(free, cleanup)? {
            return Ok(false);
        }
        Ok(self.host.available_bytes(state)? >= cleanup)
    }

    fn ensure(&self, free: u64, cleanup: u64) -> io::Result<bool> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ready) = self.check_existing(&mut written)? {
            return Ok(ready);
        }
        if free.saturating_sub(cleanup) <= self.bytes {
            return Ok(false);
        }
        *written = self.create()?;
        Ok(written.is_none())
    }

    /// Whether the reserve at the path is ready, or `None` when the path
    /// is vacant.
    fn check_existing(&self, written: &mut Option<Written>) -> io::Result<Option<bool>> {
        let metadata = match fs::symlink_metadata(&self.path) {
            Ok(metadata) if !metadata.is_file() => {
                return Err(io::Error::other("invalid reserve file"));
            }
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                *written = None;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        match self.verdict(&metadata, written.take(), Instant::now()) {
            Verdict::Allocated => Ok(Some(true)),
            Verdict::Pending(pending) => {
                *written = Some(pending);
                Ok(Some(false))
            }
            Verdict::Unallocated => {
                self.release()?;
                Ok(None)
            }
            Verdict::Underallocated => {
                self.release()?;
                Err(io::Error::other(format!(
                    "filesystem did not allocate the full store reserve within {} seconds \
                     of syncing it",
                    BLOCK_COUNT_DEADLINE.as_secs()
                )))
            }
        }
    }

    /// The new reserve, if its block count still lags behind its data.
    fn create(&self) -> io::Result<Option<Written>> {
        let file = File::create_new(&self.path)?;
        let metadata = self
            .allocate(&file)
            .inspect_err(|_| self.release_or_log())?;
        Ok((!self.allocated(&metadata)).then(|| Written::of(&metadata, Instant::now())))
    }

    fn verdict(&self, metadata: &fs::Metadata, written: Option<Written>, now: Instant) -> Verdict {
        if self.allocated(metadata) {
            return Verdict::Allocated;
        }
        match written {
            Some(written) if written.describes(metadata) && metadata.len() == self.bytes => {
                if now.duration_since(written.synced) < BLOCK_COUNT_DEADLINE {
                    Verdict::Pending(written)
                } else {
                    Verdict::Underallocated
                }
            }
            _ => Verdict::Unallocated,
        }
    }

    fn allocated(&self, metadata: &fs::Metadata) -> bool {
        metadata.len() == self.bytes && (self.allocated_bytes)(metadata) >= self.bytes
    }

    /// The synced reserve's metadata, whose block count may lag behind the
    /// written data.
    fn allocate(&self, file: &File) -> io::Result<fs::Metadata> {
        match (self.preallocate)(file, self.bytes) {
            Ok(()) => {
                let metadata = Self::synced_metadata(file)?;
                if self.allocated(&metadata) {
                    return Ok(metadata);
                }
            }
            Err(Errno::OPNOTSUPP | Errno::NOSYS) => {}
            Err(error) => return Err(error.into()),
        }
        self.write_reserve(file)?;
        Self::synced_metadata(file)
    }

    fn synced_metadata(file: &File) -> io::Result<fs::Metadata> {
        file.sync_all()?;
        Self::linked_metadata(file)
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
