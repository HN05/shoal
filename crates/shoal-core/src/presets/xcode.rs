use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use super::write_if_changed;

pub(crate) const XCCONFIG: &str = "shoal.xcconfig";
pub(crate) const BIN: &str = "bin";
const PACKAGES: &str = "SourcePackages";
pub const PINS: &str = "Package.resolved";

/// Emptying caches can delete `data` while the files stay. Files whose content
/// is current stay untouched, since Xcode rebuilds its build description when
/// an xcconfig changes.
pub(crate) fn prepare(directory: &Path, data: &Path) -> Result<()> {
    write_if_changed(&directory.join(XCCONFIG), &xcconfig(data), 0o644)?;
    fs::create_dir_all(directory.join(BIN))?;
    write_if_changed(
        &directory.join(BIN).join("xcodebuild"),
        &wrapper(data),
        0o755,
    )
}

/// `$(OBJROOT)` is `<DerivedData>/Build/Intermediates.noindex`; no setting
/// names the DerivedData folder itself. A missing workspace path maps a
/// path no build uses rather than every path.
fn xcconfig(data: &Path) -> String {
    format!(
        "// Written by Shoal for the xcode preset.
COMPILATION_CACHE_ENABLE_CACHING = YES
COMPILATION_CACHE_CAS_PATH = {cas}
SWIFT_ENABLE_PREFIX_MAPPING = YES
CLANG_ENABLE_PREFIX_MAPPING = YES
SWIFT_ENABLE_PROJECT_PREFIX_MAPPING = YES
CLANG_ENABLE_PROJECT_PREFIX_MAPPING = YES
SHOAL_DERIVED_DATA = $(OBJROOT:dir:standardizepath:dir:standardizepath)
SHOAL_PREFIX_MAPPINGS = $(SHOAL_DERIVED_DATA)=/^derived-data $({workspace}:default=/nonexistent)=/^workspace
SWIFT_OTHER_PREFIX_MAPPINGS = $(inherited) $(SHOAL_PREFIX_MAPPINGS)
CLANG_OTHER_PREFIX_MAPPINGS = $(inherited) $(SHOAL_PREFIX_MAPPINGS)
",
        cas = data.join("CompilationCache.noindex").display(),
        workspace = crate::env::WORKSPACE_PATH,
    )
}

/// Must match the key the wrapper computes.
pub fn checkouts_key(pins: &[u8]) -> String {
    hex::encode(&Sha256::digest(pins)[..8])
}

/// A build that resolves packages can rewrite its `Package.resolved` while it
/// runs, so keys alone cannot show a checkout unused.
pub fn prune_checkouts(
    directory: &Path,
    used: &HashSet<String>,
    unused_since: SystemTime,
) -> Result<Vec<PathBuf>> {
    let packages = directory.join(PACKAGES);
    match fs::symlink_metadata(&packages) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        metadata => ensure!(
            metadata
                .with_context(|| format!("read {}", packages.display()))?
                .is_dir(),
            "{} is not a directory, so its entries lie outside the cache",
            packages.display()
        ),
    }
    let entries =
        fs::read_dir(&packages).with_context(|| format!("read {}", packages.display()))?;
    let mut deleted = Vec::new();
    for entry in entries {
        let entry = entry?;
        if used.contains(&*entry.file_name().to_string_lossy())
            || entry.metadata()?.modified()? >= unused_since
        {
            continue;
        }
        let checkouts = entry.path();
        fs::remove_dir_all(&checkouts)
            .with_context(|| format!("delete {}", checkouts.display()))?;
        deleted.push(checkouts);
    }
    Ok(deleted)
}

/// Finds the `Package.resolved` of the project or workspace `xcodebuild`
/// builds, as `xcodebuild` picks it: a named container, or else the
/// directory's project ahead of its workspace. The checkouts are keyed by
/// that file's content, and each build marks the ones it uses.
/// A caller's own `-clonedSourcePackagesDirPath` wins. Emptying caches
/// deletes `data`, so the wrapper creates it again for the compilation
/// cache. It adds the concurrency flags the build tool adds, for a command
/// that runs `xcodebuild` from a script.
fn wrapper(data: &Path) -> String {
    let quoted = |path: &Path| path.display().to_string().replace('\'', r"'\''");
    format!(
        r#"#!/bin/sh
# Written by Shoal for the xcode preset.
mkdir -p '{data}'
container= next= cloned= jobs= workers= destinations=
for argument in "$@"; do
  if [ -n "$next" ]; then container=$argument next=; continue; fi
  case $argument in
    -project|-workspace) next=1 ;;
    -clonedSourcePackagesDirPath) cloned=1 ;;
    -jobs) jobs=1 ;;
    -parallel-testing-worker-count) workers=1 ;;
    -maximum-concurrent-test-simulator-destinations) destinations=1 ;;
  esac
done
granted=${{{granted}:-}}
if [ -n "$granted" ]; then
  [ -n "$jobs" ] || set -- -jobs "$granted" "$@"
  [ -n "$workers" ] || set -- -parallel-testing-worker-count "$granted" "$@"
  [ -n "$destinations" ] || set -- -maximum-concurrent-test-simulator-destinations 1 "$@"
fi
if [ -n "$cloned" ]; then exec /usr/bin/xcodebuild "$@"; fi
if [ -z "$container" ]; then
  for candidate in *.xcodeproj *.xcworkspace; do
    if [ -e "$candidate" ]; then container=$candidate; break; fi
  done
fi
case $container in
  *.xcworkspace) resolved=$container/xcshareddata/swiftpm/Package.resolved ;;
  *.xcodeproj) resolved=$container/project.xcworkspace/xcshareddata/swiftpm/Package.resolved ;;
  *) resolved=Package.resolved ;;
esac
if [ -f "$resolved" ]; then
  checkouts='{packages}'/$(shasum -a 256 < "$resolved" | cut -c1-16)
  mkdir -p "$checkouts" && touch "$checkouts"
  exec /usr/bin/xcodebuild -clonedSourcePackagesDirPath "$checkouts" "$@"
fi
exec /usr/bin/xcodebuild "$@"
"#,
        data = quoted(data),
        packages = quoted(&data.join(PACKAGES)),
        granted = crate::build_tools::xcode::JOBS_VARIABLE,
    )
}

#[cfg(test)]
mod tests;
