//! A machine's stage of a rollout's release, the hub's own and each
//! member's alike: the release downloaded and checked into the state
//! directory, or the binary Homebrew replaced.
use std::{path::Path, time::Duration};

use anyhow::{Context as _, Result};
use shoal_core::{
    paths::StateFiles as _,
    service,
    update::{self, Installed, RELEASES, Release, Target, discard_kept, platform, way::Way},
};
use shoal_protocol::hub::rollouts::Stage;

use super::decide::Staging;
use crate::{Hub, log};

/// How often a machine Homebrew installed looks whether `brew upgrade`
/// replaced its binary.
const UPGRADE_POLL: Duration = Duration::from_secs(30);

impl Hub {
    /// Stage `version` here, the `way` this machine takes releases: a
    /// downloaded installation keeps it in the state directory, and one
    /// Homebrew installed counts as staged once Homebrew replaced its
    /// binary with it.
    pub(crate) async fn stage_here(&self, version: &str, way: Result<Way>) -> Staging {
        let staged = match way {
            Ok(Way::Install(installation)) => self.keep_release(version, &installation).await,
            Ok(Way::Homebrew) if !homebrew_reaches(version) => {
                return Staging::Not(Stage::WontFollow {
                    why: format!(
                        "Homebrew installed Shoal {OWN_VERSION} there, and never installs the older {version}"
                    ),
                });
            }
            Ok(Way::Homebrew) => homebrew_staged(version).await,
            Ok(Way::Manual { why }) => {
                return Staging::Not(Stage::WontFollow {
                    why: why.to_owned(),
                });
            }
            Err(error) => Err(error),
        };
        match staged {
            Ok(staging) => staging,
            Err(error) => Staging::Not(Stage::Failed {
                error: crate::shown(&format!("{error:#}")),
            }),
        }
    }

    /// Download and check `version` for `installation` into the state
    /// directory.
    async fn keep_release(
        &self,
        version: &str,
        installation: &update::Installation,
    ) -> Result<Staging> {
        let kept = self.paths.staged_release();
        if let Some(schema) = kept_schema(&kept, version, installation).await {
            return Ok(Staging::Staged { schema });
        }
        log!("hub: staging Shoal {version} for the hub's rollout");
        let target = Target::Exact(version.to_owned());
        let release = Release::of(&self.http, RELEASES, installation, &target).await?;
        let schema = release.keep(&self.http, installation, &kept).await?;
        log!("hub: staged Shoal {version}");
        Ok(Staging::Staged { schema })
    }

    /// Install the release the state directory keeps of `version` over
    /// this machine's downloaded installation, from which it then goes. One
    /// that Homebrew installed has it in place already.
    pub(crate) async fn install_kept(&self, version: &str) -> Result<()> {
        let installation = match Installed::current()? {
            Installed::Homebrew => return Ok(()),
            Installed::Downloaded(installation) => installation,
        };
        let kept = self.paths.staged_release();
        let suffix = installation.asset_suffix(&platform()?);
        let release = (Release::kept(&kept, &suffix, version)?)
            .with_context(|| format!("the state directory keeps no staged Shoal {version}"))?;
        release.stage_kept(&kept, &installation).await?.install()?;
        log!("hub: installed Shoal {version}, which the rollout staged");
        discard_kept(&kept)
    }

    /// Forget the release the state directory keeps, as once its rollout
    /// ended without a switch.
    pub(crate) fn discard_staged(&self) {
        if let Err(error) = discard_kept(&self.paths.staged_release()) {
            log!("hub: could not remove the staged release: {error:#}");
        }
    }
}

/// The version of the state `version` writes, when the directory `kept`
/// holds a copy of it for `installation` that still checks, as one an
/// earlier stage left; none otherwise, which downloads it again.
async fn kept_schema(
    kept: &Path,
    version: &str,
    installation: &update::Installation,
) -> Option<i64> {
    let suffix = installation.asset_suffix(&platform().ok()?);
    let release = Release::kept(kept, &suffix, version).ok()??;
    match release.check_kept(installation, kept).await {
        Ok(schema) => Some(schema),
        Err(error) => {
            log!(
                "hub: the staged Shoal {version} no longer checks, so it downloads again: {error:#}"
            );
            None
        }
    }
}

/// The version of the Shoal this daemon runs.
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Wait until Homebrew installed `version` here, while `still` holds,
/// and say what that staged; none once `still` no longer holds.
pub(crate) async fn upgraded(version: &str, still: impl Fn() -> bool) -> Option<Staging> {
    loop {
        tokio::time::sleep(UPGRADE_POLL).await;
        if !still() {
            return None;
        }
        let installed = match installed_version().await {
            Ok(installed) => installed,
            Err(error) => {
                log!("hub: the release Homebrew installed was not read: {error:#}");
                continue;
            }
        };
        if installed == version {
            return Some(homebrew_staged(version).await.unwrap_or_else(|error| {
                Staging::Not(Stage::Failed {
                    error: crate::shown(&format!("{error:#}")),
                })
            }));
        }
        if update::is_newer(&installed, version).unwrap_or(false) {
            return Some(Staging::Not(Stage::Failed {
                error: format!("Homebrew installed Shoal {installed} instead of {version}"),
            }));
        }
    }
}

/// Whether Homebrew can bring this machine to `version`: it only ever
/// upgrades, so never to a release older than the one running here.
pub(crate) fn homebrew_reaches(version: &str) -> bool {
    !update::is_newer(OWN_VERSION, version).unwrap_or(false)
}

/// What Homebrew staged of `version` here: the release, once it replaced
/// the binary the daemon restarts onto with it, else the upgrade the user
/// is to run.
async fn homebrew_staged(version: &str) -> Result<Staging> {
    let executable = service::executable(None)?;
    if update::version_of(&executable).await? != version {
        return Ok(Staging::Not(Stage::Upgrade));
    }
    let schema = update::state_version(&executable).await?;
    Ok(Staging::Staged { schema })
}

/// The version of the Shoal the daemon restarts onto, which Homebrew may
/// have replaced.
pub(crate) async fn installed_version() -> Result<String> {
    update::version_of(&service::executable(None)?).await
}
