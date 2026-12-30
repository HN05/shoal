use std::io::{ErrorKind, Read, Write};

use anyhow::{Context as _, Result, bail, ensure};
use ring::digest::{Context, SHA256};
use serde::Deserialize;

use crate::TrustedKeys;

/// Raise it, with `scripts/release_signing.py`, only for a change that an
/// installed verifier must refuse. It ignores fields, components and targets
/// it does not know.
const FORMAT: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    Shoal,
    Privileged,
}

impl Component {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Shoal => "shoal",
            Self::Privileged => "shoal-privileged",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    LinuxArm64,
    LinuxX86_64,
}

impl Target {
    /// The target of this machine's releases, where they are signed.
    pub fn current() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "aarch64") => Some(Self::LinuxArm64),
            ("linux", "x86_64") => Some(Self::LinuxX86_64),
            _ => None,
        }
    }

    pub(crate) fn triple(self) -> &'static str {
        match self {
            Self::LinuxArm64 => "aarch64-unknown-linux-musl",
            Self::LinuxX86_64 => "x86_64-unknown-linux-musl",
        }
    }
}

/// What a trusted key signed for one release.
#[derive(Debug)]
pub struct Manifest {
    version: String,
    artifacts: Vec<Entry>,
}

#[derive(Deserialize)]
struct Format {
    format: u64,
}

#[derive(Deserialize)]
struct Document {
    version: String,
    artifacts: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize)]
struct Entry {
    component: String,
    target: String,
    asset: String,
    size: u64,
    sha256: String,
}

impl Manifest {
    pub fn verify(manifest: &[u8], signatures: &str, keys: &TrustedKeys) -> Result<Self> {
        keys.check(manifest, signatures)?;
        let Format { format } =
            serde_json::from_slice(manifest).context("read the release manifest's format")?;
        ensure!(
            format == FORMAT,
            "the release manifest has format {format}, and this build reads {FORMAT}"
        );
        let Document { version, artifacts } =
            serde_json::from_slice(manifest).context("read the release manifest")?;
        Ok(Self { version, artifacts })
    }

    /// An older release's manifest stays valid, so the caller names the
    /// version it wants and decides whether it may downgrade.
    pub fn artifact(
        &self,
        version: &str,
        component: Component,
        target: Target,
    ) -> Result<Artifact> {
        ensure!(
            self.version == version,
            "the signed release is version {}, not {version}",
            self.version
        );
        let (component, target) = (component.id(), target.triple());
        let mut matching = (self.artifacts.iter())
            .filter(|entry| entry.component == component && entry.target == target);
        match (matching.next(), matching.next()) {
            (Some(entry), None) => entry.artifact(),
            (None, _) => bail!("release {version} signs no {component} for {target}"),
            (Some(_), Some(_)) => {
                bail!("release {version} signs more than one {component} for {target}")
            }
        }
    }
}

impl Entry {
    fn artifact(&self) -> Result<Artifact> {
        let mut sha256 = [0; 32];
        hex::decode_to_slice(&self.sha256, &mut sha256)
            .with_context(|| format!("read the signed digest of {}", self.asset))?;
        Ok(Artifact {
            asset: self.asset.clone(),
            size: self.size,
            sha256,
        })
    }
}

/// One executable of a verified release.
#[derive(Debug, PartialEq, Eq)]
pub struct Artifact {
    asset: String,
    size: u64,
    sha256: [u8; 32],
}

impl Artifact {
    /// The name of the release asset that holds the executable.
    pub fn asset(&self) -> &str {
        &self.asset
    }

    /// Copy the executable from `source`, and fail unless it is the signed
    /// one. Verify the copy you will run: write it where only you can, and
    /// make it executable once this succeeds. A failure leaves unverified
    /// bytes in `destination`, at most the signed size.
    pub fn copy_verified(&self, source: impl Read, destination: &mut impl Write) -> Result<()> {
        let mut source = source.take(self.size);
        let mut digest = Context::new(&SHA256);
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = self.read(&mut source, &mut buffer)?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
            destination
                .write_all(&buffer[..read])
                .with_context(|| format!("copy {}", self.asset))?;
        }
        let whole = source.limit() == 0;
        let more = self.read(&mut source.into_inner(), &mut [0])? != 0;
        ensure!(
            whole && !more && digest.finish().as_ref() == self.sha256,
            "{} is not the signed executable",
            self.asset
        );
        Ok(())
    }

    fn read(&self, source: &mut impl Read, buffer: &mut [u8]) -> Result<usize> {
        loop {
            match source.read(buffer) {
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                result => return result.with_context(|| format!("read {}", self.asset)),
            }
        }
    }
}
