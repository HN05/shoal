mod fetch;

use std::{
    fs, io,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result, bail, ensure};
use sha2::{Digest as _, Sha256};
use shoal_http::Client;
use shoal_subprocess::Run;
use tokio::process::Command;

use crate::tools::Tool;

pub mod way;

pub const RELEASES: &str = "https://github.com/HN05/shoal/releases";
pub const HOMEBREW_UPGRADE: &str = "brew upgrade hn05/tap/shoal";

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub enum Installed {
    Homebrew,
    Downloaded(Installation),
}

impl Installed {
    pub fn current() -> Result<Self> {
        let path = fs::canonicalize(crate::process::executable::invoked_executable()?)
            .context("resolve the shoal executable")?;
        Ok(Self::of(&path))
    }

    fn of(binary: &Path) -> Self {
        match homebrew_installed(binary) {
            true => Self::Homebrew,
            false => Self::Downloaded(Installation::of(binary)),
        }
    }

    pub fn downloaded(self) -> Result<Installation> {
        match self {
            Self::Downloaded(installation) => Ok(installation),
            Self::Homebrew => {
                bail!("Homebrew installed this shoal; update it with {HOMEBREW_UPGRADE}")
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Installation {
    Binary(PathBuf),
    Bundle(PathBuf),
}

impl Installation {
    fn of(binary: &Path) -> Self {
        match crate::fsutil::executables::app_bundle(binary) {
            Some(bundle) => Self::Bundle(bundle.to_owned()),
            None => Self::Binary(binary.to_owned()),
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Binary(path) | Self::Bundle(path) => path,
        }
    }

    pub fn asset_suffix(&self, platform: &str) -> String {
        match self {
            Self::Binary(_) => format!("-{platform}"),
            Self::Bundle(_) => format!("-{platform}-app.tar.gz"),
        }
    }

    async fn unpack(&self, asset: &Path, directory: &Path) -> Result<PathBuf> {
        match self {
            Self::Binary(_) => {
                fs::set_permissions(asset, fs::Permissions::from_mode(0o755))
                    .with_context(|| format!("make {} executable", asset.display()))?;
                Ok(asset.to_owned())
            }
            Self::Bundle(_) => unpack_bundle(asset, directory).await,
        }
    }

    fn executable(&self, unpacked: &Path) -> PathBuf {
        match self {
            Self::Binary(_) => unpacked.to_owned(),
            Self::Bundle(_) => unpacked.join("Contents/MacOS/shoal"),
        }
    }

    /// Running commands keep the files they started from. A bundle is swapped
    /// in one step, so no command finds it missing.
    fn replace_with(&self, unpacked: &Path) -> Result<()> {
        match self {
            Self::Binary(target) => fs::rename(unpacked, target),
            Self::Bundle(target) => exchange(unpacked, target),
        }
        .with_context(|| format!("replace {}", self.path().display()))
    }
}

#[cfg(target_os = "macos")]
fn exchange(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt as _};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both arguments are NUL-terminated paths that outlive the call.
    match unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(not(target_os = "macos"))]
fn exchange(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "only macOS installs Shoal as an app bundle",
    ))
}

fn homebrew_installed(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "Cellar")
}

/// The platform is spelled as in `release-targets.txt`.
pub fn platform() -> Result<String> {
    let os = match std::env::consts::OS {
        os @ ("macos" | "linux") => os,
        os => bail!("Shoal releases do not support {os}"),
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        arch => bail!("Shoal releases do not support {arch}"),
    };
    Ok(format!("{os}-{arch}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Latest,
    Exact(String),
}

impl Target {
    pub fn of(version: Option<String>) -> Self {
        version.map_or(Self::Latest, Self::Exact)
    }

    pub fn replaces(&self, release: &str, current: &str) -> Result<bool> {
        match self {
            Self::Latest => is_newer(release, current),
            Self::Exact(_) => Ok(release != current),
        }
    }
}

pub fn is_newer(candidate: &str, current: &str) -> Result<bool> {
    Ok(version(candidate)? > version(current)?)
}

fn version(text: &str) -> Result<(u64, u64, u64)> {
    let parts = text
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u64>, _>>()
        .ok();
    match parts.as_deref() {
        Some(&[major, minor, patch]) => Ok((major, minor, patch)),
        _ => bail!("not a MAJOR.MINOR.PATCH version: {text}"),
    }
}

#[derive(Debug, PartialEq)]
pub struct Release {
    base: String,
    version: String,
    asset: String,
    sha256: String,
}

impl Release {
    pub async fn find(http: &Client, base: &str, target: &Target, suffix: &str) -> Result<Self> {
        let (checksums, which) = match target {
            Target::Latest => (format!("{base}/latest/download/SHA256SUMS"), "the latest"),
            Target::Exact(wanted) => {
                version(wanted)?;
                (format!("{base}/download/v{wanted}/SHA256SUMS"), "the")
            }
        };
        let checksums = fetch::text(http, &checksums, DOWNLOAD_TIMEOUT, MAX_CHECKSUMS_BYTES)
            .await
            .with_context(|| format!("fetch {which} release's checksums"))?;
        let release = Self::from_checksums(base, suffix, &checksums)?;
        if let Target::Exact(wanted) = target {
            ensure!(
                &release.version == wanted,
                "the checksums of release {wanted} name version {}",
                release.version
            );
        }
        Ok(release)
    }

    fn from_checksums(base: &str, suffix: &str, checksums: &str) -> Result<Self> {
        checksums
            .lines()
            .find_map(|line| {
                let (sha256, asset) = line.split_once("  ")?;
                let version = asset.strip_prefix("shoal-v")?.strip_suffix(suffix)?;
                Some(Self {
                    base: base.to_owned(),
                    version: version.to_owned(),
                    asset: asset.to_owned(),
                    sha256: sha256.to_owned(),
                })
            })
            .with_context(|| format!("the release has no shoal-v*{suffix} asset"))
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub async fn stage<'a>(
        &self,
        http: &Client,
        installation: &'a Installation,
    ) -> Result<StagedRelease<'a>> {
        let staging = staging_directory(installation.path())?;
        let asset = staging.path().join(&self.asset);
        self.download(http, &asset).await?;
        self.unpack_checked(installation, staging, &asset).await
    }

    /// Stage this release from the copy `directory` keeps, as
    /// [`Release::keep`] left it, without downloading it again.
    pub async fn stage_kept<'a>(
        &self,
        directory: &Path,
        installation: &'a Installation,
    ) -> Result<StagedRelease<'a>> {
        let staging = staging_directory(installation.path())?;
        let asset = staging.path().join(&self.asset);
        fs::copy(directory.join(&self.asset), &asset)
            .with_context(|| format!("copy the kept {}", self.asset))?;
        self.unpack_checked(installation, staging, &asset).await
    }

    /// Check `asset`, which `staging` holds, and unpack it there for
    /// installing over `installation`.
    async fn unpack_checked<'a>(
        &self,
        installation: &'a Installation,
        staging: tempfile::TempDir,
        asset: &Path,
    ) -> Result<StagedRelease<'a>> {
        self.verify(asset)?;
        let unpacked = installation.unpack(asset, staging.path()).await?;
        self.check_version(&installation.executable(&unpacked))
            .await?;
        Ok(StagedRelease {
            installation,
            unpacked,
            _staging: staging,
        })
    }

    /// Download and check this release into `directory`, in place of what
    /// it kept, for a later process to install over an installation like
    /// `installation`, returning the version of the state the release
    /// writes. `directory` changes only once the release checks.
    pub async fn keep(
        &self,
        http: &Client,
        installation: &Installation,
        directory: &Path,
    ) -> Result<i64> {
        let parent = directory
            .parent()
            .context("the kept release's directory has no parent")?;
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        let keeping = tempfile::Builder::new()
            .prefix(".keeping-")
            .tempdir_in(parent)
            .with_context(|| format!("create a download directory in {}", parent.display()))?;
        let asset = keeping.path().join(&self.asset);
        self.download(http, &asset).await?;
        self.verify(&asset)?;
        let schema = self.checked_state_version(installation, &asset).await?;
        fs::write(
            keeping.path().join(KEPT_CHECKSUMS),
            format!("{}  {}\n", self.sha256, self.asset),
        )?;
        discard_kept(directory)?;
        fs::rename(keeping.keep(), directory)
            .with_context(|| format!("move the release into {}", directory.display()))?;
        Ok(schema)
    }

    /// Check the copy `directory` keeps of this release, as
    /// [`Release::kept`] found it, again for `installation`, returning the
    /// version of the state it writes.
    pub async fn check_kept(&self, installation: &Installation, directory: &Path) -> Result<i64> {
        let asset = directory.join(&self.asset);
        self.verify(&asset)?;
        self.checked_state_version(installation, &asset).await
    }

    /// The version of the state this release writes, which its `asset`
    /// unpacked for `installation` reports once its version checks. The
    /// unpacked copy goes; the asset stays.
    async fn checked_state_version(
        &self,
        installation: &Installation,
        asset: &Path,
    ) -> Result<i64> {
        let directory = asset.parent().context("the asset has no directory")?;
        let unpacking = tempfile::tempdir_in(directory)?;
        let unpacked = installation.unpack(asset, unpacking.path()).await?;
        let executable = installation.executable(&unpacked);
        self.check_version(&executable).await?;
        state_version(&executable).await
    }

    /// The release `directory` keeps, as [`Release::keep`] left it, when it
    /// is `version` and its asset ends in `suffix`.
    pub fn kept(directory: &Path, suffix: &str, version: &str) -> Result<Option<Self>> {
        let checksums = match fs::read_to_string(directory.join(KEPT_CHECKSUMS)) {
            Ok(checksums) => checksums,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("read the kept release's checksums"),
        };
        let release = Self::from_checksums("", suffix, &checksums)?;
        let whole = directory.join(&release.asset).is_file();
        Ok((release.version == version && whole).then_some(release))
    }

    async fn download(&self, http: &Client, destination: &Path) -> Result<()> {
        let url = format!("{}/download/v{}/{}", self.base, self.version, self.asset);
        fetch::file(http, &url, destination, DOWNLOAD_TIMEOUT)
            .await
            .with_context(|| format!("download {}", self.asset))
    }

    fn verify(&self, asset: &Path) -> Result<()> {
        let digest = Sha256::digest(fs::read(asset)?);
        let actual = hex::encode(digest);
        ensure!(
            actual == self.sha256,
            "{} does not match its published checksum",
            self.asset
        );
        Ok(())
    }

    async fn check_version(&self, binary: &Path) -> Result<()> {
        let reported = version_of(binary).await?;
        ensure!(
            reported == self.version,
            "the downloaded shoal reports version {reported:?} instead of {}",
            self.version
        );
        Ok(())
    }
}

/// The file beside a kept release's asset that names it and its checksum.
const KEPT_CHECKSUMS: &str = "SHA256SUMS";

/// Remove the release `directory` keeps, if any.
pub fn discard_kept(directory: &Path) -> Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("remove {}", directory.display()))
        }
        _ => Ok(()),
    }
}

/// The Shoal version `binary` reports.
pub async fn version_of(binary: &Path) -> Result<String> {
    let output = run_shoal(binary, &["--version"]).await?;
    let output = output.trim();
    output
        .strip_prefix("shoal ")
        .map(str::to_owned)
        .with_context(|| format!("{} reports {output:?} as its version", binary.display()))
}

/// The version of the state that the Shoal `binary` writes, as its
/// `shoal internal state-version` prints it.
pub async fn state_version(binary: &Path) -> Result<i64> {
    let output = run_shoal(binary, &["internal", "state-version"]).await?;
    let output = output.trim();
    output.parse().with_context(|| {
        format!(
            "{} prints {output:?} as the version of its state",
            binary.display()
        )
    })
}

/// What the Shoal `binary` prints for `arguments`.
async fn run_shoal(binary: &Path, arguments: &[&str]) -> Result<String> {
    let mut command = Command::new(binary);
    crate::env::hand_down(command.as_std_mut());
    command.args(arguments);
    Run::new(command)
        .timeout(Duration::from_secs(30))
        .output_limit(4096)
        .output()
        .await
        .with_context(|| format!("run {}", binary.display()))
}

#[must_use = "a staged release replaces nothing until installed"]
pub struct StagedRelease<'a> {
    installation: &'a Installation,
    unpacked: PathBuf,
    _staging: tempfile::TempDir,
}

impl StagedRelease<'_> {
    pub fn install(self) -> Result<()> {
        self.installation.replace_with(&self.unpacked)
    }
}

pub async fn update(
    http: &Client,
    base: &str,
    installation: &Installation,
    target: &Target,
) -> Result<Option<String>> {
    let release = Release::of(http, base, installation, target).await?;
    let Some(staged) = release.stage_replacing(http, installation, target).await? else {
        return Ok(None);
    };
    staged.install()?;
    Ok(Some(release.version))
}

impl Release {
    pub async fn of(
        http: &Client,
        base: &str,
        installation: &Installation,
        target: &Target,
    ) -> Result<Self> {
        Self::find(http, base, target, &installation.asset_suffix(&platform()?)).await
    }

    pub async fn stage_replacing<'a>(
        &self,
        http: &Client,
        installation: &'a Installation,
        target: &Target,
    ) -> Result<Option<StagedRelease<'a>>> {
        if !target.replaces(self.version(), env!("CARGO_PKG_VERSION"))? {
            return Ok(None);
        }
        self.stage(http, installation).await.map(Some)
    }
}

/// The directory sits beside `target`, so its replacement renames over it on
/// the same filesystem.
fn staging_directory(target: &Path) -> Result<tempfile::TempDir> {
    let directory = target
        .parent()
        .context("the shoal installation has no directory")?;
    tempfile::Builder::new()
        .prefix(".shoal-update-")
        .tempdir_in(directory)
        .with_context(|| format!("create a download directory in {}", directory.display()))
}

async fn unpack_bundle(archive: &Path, directory: &Path) -> Result<PathBuf> {
    const BUNDLE: &str = "Shoal.app";
    let mut tar = Command::new(Tool::Tar.program());
    crate::env::hand_down(tar.as_std_mut());
    tar.arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(directory)
        .arg(BUNDLE);
    Run::new(tar)
        .timeout(DOWNLOAD_TIMEOUT)
        .checked()
        .await
        .context("unpack Shoal.app from the release archive")?;
    Ok(directory.join(BUNDLE))
}

#[cfg(test)]
mod tests;
