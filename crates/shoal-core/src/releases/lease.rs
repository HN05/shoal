use std::{
    fs::{self, File},
    io,
    os::unix::fs::{DirBuilderExt as _, MetadataExt as _},
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};

use super::{LOCK, Releases, TEMPORARY};

pub(crate) struct Lease {
    pub(crate) lock: File,
    pub(crate) executable: PathBuf,
}

/// The sweep may remove a copy before it is locked.
const ATTEMPTS: usize = 3;

impl Releases {
    pub(crate) fn lease(&self, executable: &Path) -> io::Result<Option<Lease>> {
        let Some(release) = Release::of(executable)? else {
            return Ok(None);
        };
        let copy = self.root.join(&release.name);
        for _ in 0..ATTEMPTS {
            if !copy.join(LOCK).exists() {
                self.create(&release.bundle, &copy)?;
            }
            if let Some(lock) = lock_shared(&copy)? {
                return Ok(Some(Lease {
                    lock,
                    executable: copy.join(&release.program),
                }));
            }
        }
        Err(io::Error::other(format!(
            "{} was removed before it could be locked",
            copy.display()
        )))
    }

    /// The copy goes through a temporary directory, so it appears whole. One
    /// another process put there meanwhile serves as well.
    fn create(&self, bundle: &Path, copy: &Path) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)?;
        let temporary = tempfile::Builder::new()
            .prefix(TEMPORARY)
            .tempdir_in(&self.root)?;
        crate::fsutil::copy::clone_or_copy(
            bundle,
            &temporary
                .path()
                .join(bundle.file_name().unwrap_or_default()),
        )?;
        File::create(temporary.path().join(LOCK))?;
        match fs::rename(temporary.path(), copy) {
            Ok(()) => {
                let _ = temporary.keep();
                Ok(())
            }
            Err(_) if copy.join(LOCK).exists() => Ok(()),
            Err(error) => Err(error),
        }
    }
}

pub(super) struct Release {
    bundle: PathBuf,
    program: PathBuf,
    pub(super) name: String,
}

impl Release {
    pub(super) fn of(executable: &Path) -> io::Result<Option<Self>> {
        let executable = fs::canonicalize(executable)?;
        let Some(bundle) = crate::fsutil::executables::app_bundle(&executable) else {
            return Ok(None);
        };
        let program = Path::new(bundle.file_name().unwrap_or_default())
            .join(executable.strip_prefix(bundle).map_err(io::Error::other)?);
        Ok(Some(Self {
            name: copy_name(bundle, &executable)?,
            bundle: bundle.to_owned(),
            program,
        }))
    }
}

pub(super) fn in_bundle(executable: &Path) -> bool {
    fs::canonicalize(executable)
        .is_ok_and(|executable| crate::fsutil::executables::app_bundle(&executable).is_some())
}

/// Holds the start of the main program's SHA-256, so two builds of one version
/// never share a copy.
fn copy_name(bundle: &Path, executable: &Path) -> io::Result<String> {
    let info =
        plist::Value::from_file(bundle.join("Contents/Info.plist")).map_err(io::Error::other)?;
    let version = info
        .as_dictionary()
        .and_then(|info| info.get("CFBundleShortVersionString"))
        .and_then(plist::Value::as_string)
        .ok_or_else(|| io::Error::other(format!("{} has no version", bundle.display())))?;
    let digest = Sha256::digest(fs::read(executable)?);
    let hash = hex::encode(&digest[..6]);
    Ok(format!("{version}-{hash}"))
}

fn lock_shared(copy: &Path) -> io::Result<Option<File>> {
    let path = copy.join(LOCK);
    let lock = match File::open(&path) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    lock.lock_shared()?;
    // The sweep moves a copy aside before it lets go of the lock, so a lock
    // this waited for may belong to a copy that is gone.
    let held = lock.metadata()?;
    let current = match fs::metadata(&path) {
        Ok(current) => current,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(((held.dev(), held.ino()) == (current.dev(), current.ino())).then_some(lock))
}

#[cfg(test)]
pub(super) mod tests;
