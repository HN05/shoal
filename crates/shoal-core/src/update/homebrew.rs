//! Upgrade a Homebrew installation of Shoal through Homebrew, which owns it.
use std::{
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

use anyhow::{Context as _, Result};
use serde::Deserialize;
use shoal_subprocess::Run;
use tokio::process::Command;

const FORMULA: &str = formula!();
/// How long one `brew` command may take, which fetches taps or a release.
const BREW_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const MAX_INFO_BYTES: usize = 1024 * 1024;

/// A Homebrew installation, by the prefix whose `Cellar` holds it.
#[derive(Debug, PartialEq)]
pub struct Homebrew {
    prefix: PathBuf,
}

impl Homebrew {
    /// The installation of `binary`, a path without symlinks, when it lies
    /// in a Homebrew `Cellar`.
    pub(super) fn of(binary: &Path) -> Option<Self> {
        let cellar = binary
            .ancestors()
            .find(|directory| directory.file_name() == Some("Cellar".as_ref()))?;
        Some(Self {
            prefix: cellar.parent()?.to_owned(),
        })
    }

    /// The version of Shoal that the tap offers once Homebrew fetched it.
    pub async fn offered(&self) -> Result<String> {
        self.brew(&["update", "--quiet"])
            .await
            .context("update Homebrew's taps")?;
        let info = self
            .brew(&["info", "--json=v2", FORMULA])
            .await
            .with_context(|| format!("read the version of {FORMULA}"))?;
        offered_version(&info.stdout)
    }

    /// Install the version the tap offers, which [`Self::offered`] fetched.
    pub async fn upgrade(&self) -> Result<()> {
        self.brew(&["upgrade", FORMULA])
            .await
            .with_context(|| format!("upgrade {FORMULA}"))?;
        Ok(())
    }

    /// Run this prefix's `brew`, which a daemon's `PATH` may lack, without
    /// the fetch Homebrew otherwise starts on its own.
    async fn brew(&self, args: &[&str]) -> Result<Output> {
        let mut brew = Command::new(self.prefix.join("bin/brew"));
        brew.args(args)
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("HOMEBREW_NO_ENV_HINTS", "1");
        Run::new(brew)
            .timeout(BREW_TIMEOUT)
            .output_limit(MAX_INFO_BYTES)
            .checked()
            .await
    }
}

/// The stable version `brew info --json=v2` gives for the one formula it
/// was asked about.
fn offered_version(info: &[u8]) -> Result<String> {
    #[derive(Deserialize)]
    struct Info {
        formulae: Vec<Formula>,
    }
    #[derive(Deserialize)]
    struct Formula {
        versions: Versions,
    }
    #[derive(Deserialize)]
    struct Versions {
        stable: String,
    }
    let info: Info = serde_json::from_slice(info).context("read brew info's JSON")?;
    info.formulae
        .into_iter()
        .next()
        .map(|formula| formula.versions.stable)
        .with_context(|| format!("brew info names no formula {FORMULA}"))
}

#[cfg(test)]
mod tests;
