//! Whether the place opened for a queued launch ran its command. A shell
//! that discards typed input at login, for one, leaves the place idle.
use std::{path::Path, time::Duration};

use anyhow::{Context as _, Result, anyhow};
use tokio::time::Instant;

use crate::{sessions::Origin, terminal::named};

/// How long a place may take to run its command before its launch fails.
const RUNS_WITHIN: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(500);

/// A file the place worker removes once it runs; dropping it removes it.
pub(super) struct Ran(tempfile::TempPath);

impl Ran {
    pub(super) fn create() -> Result<Self> {
        let file = tempfile::Builder::new()
            .prefix("shoal-place.")
            .tempfile()
            .context("create the file the place's worker removes")?;
        Ok(Self(file.into_temp_path()))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    /// Wait until the worker in `place` removes the file. Once
    /// [`RUNS_WITHIN`] passes first, fail with what `place`'s host shows of
    /// it.
    pub(super) async fn wait(self, place: &Origin) -> Result<()> {
        let deadline = Instant::now() + RUNS_WITHIN;
        while self.0.exists() {
            if Instant::now() >= deadline {
                return Err(stalled(place).await);
            }
            tokio::time::sleep(POLL).await;
        }
        Ok(())
    }
}

/// The error of a launch that never ran in `place`, which stays open as
/// its host shows it.
async fn stalled(place: &Origin) -> anyhow::Error {
    let never_ran = "its launch never ran in the place Shoal opened for it";
    let shown = match named(place.host).places() {
        Some(places) => places.stalled_start(place).await,
        None => None,
    };
    match shown {
        Some(shown) => anyhow!("{never_ran}; {shown}"),
        None => anyhow!("{never_ran}"),
    }
}

#[cfg(test)]
mod tests;
