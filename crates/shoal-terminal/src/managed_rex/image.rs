use std::{
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Result, ensure};
use shoal_subprocess::checked_output;

use super::{inherit_lock, release::PACKAGE};

const SERVER: &str = "Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";

enum Cleanup {
    Empty,
    Image,
    Mounted,
}

struct Slot {
    lock: File,
    mount: PathBuf,
    image: PathBuf,
}

impl Slot {
    fn acquire(cache: &Path) -> Result<Self> {
        fs::create_dir_all(cache)?;
        let cache = cache.canonicalize()?;
        let lock = File::options()
            .read(true)
            .create(true)
            .append(true)
            .open(cache.join("image.lock"))?;
        lock.lock()?;
        let slot = Self {
            lock,
            mount: cache.join("volume"),
            image: cache.join(PACKAGE),
        };
        slot.clean(slot.plan()?)?;
        Ok(slot)
    }

    fn plan(&self) -> Result<Cleanup> {
        if !self.image.try_exists()? {
            return Ok(Cleanup::Empty);
        }
        if !self.mount.try_exists()? {
            return Ok(Cleanup::Image);
        }
        let volume = self.mount.symlink_metadata()?;
        ensure!(
            volume.is_dir(),
            "invalid Rex mount point {}",
            self.mount.display()
        );
        if volume.dev() == self.lock.metadata()?.dev() {
            return Ok(Cleanup::Image);
        }
        ensure!(
            self.image.is_file() && self.mount.join(SERVER).is_file(),
            "unrecognized volume at {}",
            self.mount.display()
        );
        Ok(Cleanup::Mounted)
    }

    fn clean(&self, plan: Cleanup) -> Result<()> {
        match plan {
            Cleanup::Empty => return Ok(()),
            Cleanup::Image => (),
            Cleanup::Mounted => self.detach()?,
        }
        fs::remove_file(&self.image)?;
        Ok(())
    }

    fn hdiutil(&self) -> Result<Command> {
        let mut command = Command::new("/usr/bin/hdiutil");
        inherit_lock(&mut command, &self.lock)?;
        Ok(command)
    }

    fn attach(&self, work: &Path) -> Result<()> {
        fs::rename(work.join(PACKAGE), &self.image)?;
        fs::create_dir_all(&self.mount)?;
        checked_output(
            "hdiutil",
            self.hdiutil()?
                .arg("attach")
                .arg(&self.image)
                .args(["-readonly", "-nobrowse", "-noautoopen", "-mountpoint"])
                .arg(&self.mount)
                .output(),
        )?;
        Ok(())
    }

    fn detach(&self) -> Result<()> {
        checked_output(
            "hdiutil",
            self.hdiutil()?.arg("detach").arg(&self.mount).output(),
        )?;
        Ok(())
    }
}

pub(super) async fn recover(cache: PathBuf) -> Result<()> {
    tokio::task::spawn_blocking(move || Slot::acquire(&cache).map(drop)).await?
}

pub(super) fn extract(cache: &Path, work: &Path) -> Result<()> {
    let slot = Slot::acquire(cache)?;
    slot.attach(work)?;
    let copied = fs::copy(slot.mount.join(SERVER), work.join("rex"));
    slot.clean(Cleanup::Mounted)?;
    copied?;
    Ok(())
}

#[cfg(test)]
pub(super) fn interrupt(cache: &Path, work: &Path) -> Result<()> {
    Slot::acquire(cache)?.attach(work)
}
