//! The Lua library this release embeds, which `shoal lua path` installs
//! for the hosts that load it.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::fsutil::embedded::Installation;

/// Each module of the library, by its path below the runtime directory's
/// `lua`.
#[rustfmt::skip]
const FILES: [(&str, &str); 14] = [
    ("shoal/actions.lua", include_str!("lua/shoal/actions.lua")),
    ("shoal/async.lua", include_str!("lua/shoal/async.lua")),
    ("shoal/client.lua", include_str!("lua/shoal/client.lua")),
    ("shoal/errors.lua", include_str!("lua/shoal/errors.lua")),
    ("shoal/events.lua", include_str!("lua/shoal/events.lua")),
    ("shoal/host.lua", include_str!("lua/shoal/host.lua")),
    ("shoal/init.lua", include_str!("lua/shoal/init.lua")),
    ("shoal/selectors.lua", include_str!("lua/shoal/selectors.lua")),
    ("shoal/stream.lua", include_str!("lua/shoal/stream.lua")),
    ("shoal/subscriptions.lua", include_str!("lua/shoal/subscriptions.lua")),
    ("shoal/generated/constants.lua", include_str!("lua/shoal/generated/constants.lua")),
    ("shoal/generated/methods.lua", include_str!("lua/shoal/generated/methods.lua")),
    ("shoal/generated/selectors.lua", include_str!("lua/shoal/generated/selectors.lua")),
    ("shoal/generated/types.lua", include_str!("lua/shoal/generated/types.lua")),
];

/// This release's runtime directory below `state`. It holds the modules
/// below `lua`, where Neovim's runtime path looks for them.
pub fn runtime(state: &Path) -> PathBuf {
    state.join("lua").join(env!("CARGO_PKG_VERSION"))
}

/// The `package.path` entries that load the library from `runtime`.
pub fn package_path(runtime: &Path) -> String {
    format!("{0}/lua/?.lua;{0}/lua/?/init.lua", runtime.display())
}

/// Install this release's library under `state`, and remove the runtime
/// directories of other releases. Returns this release's runtime directory.
/// A host that loaded another release keeps the modules it loaded.
pub fn install(state: &Path) -> io::Result<PathBuf> {
    let runtime = runtime(state);
    let modules = runtime.join("lua");
    Installation::plan(&modules, &FILES, "lua")?.apply(&modules)?;
    OtherReleases::plan(state)?.remove()?;
    Ok(runtime)
}

/// The runtime directories of other releases below `state`.
#[derive(Debug, PartialEq, Eq)]
struct OtherReleases(Vec<PathBuf>);

impl OtherReleases {
    /// Find them, changing nothing.
    fn plan(state: &Path) -> io::Result<Self> {
        let current = runtime(state);
        let entries = match fs::read_dir(state.join("lua")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self(Vec::new())),
            Err(error) => return Err(error),
        };
        let mut others = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path != current && path.is_dir() {
                others.push(path);
            }
        }
        Ok(Self(others))
    }

    fn remove(self) -> io::Result<()> {
        for directory in self.0 {
            match fs::remove_dir_all(&directory) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
