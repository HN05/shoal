use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
};

use crate::fsutil::embedded::Installation;

mod files;

/// The file beside the package that names its release, which the runtime
/// reads when what `shoal` prints does not read as the package expects.
const RELEASE: (&str, &str) = ("RELEASE", env!("CARGO_PKG_VERSION"));

/// The modules of `shoal.rpc`, by their paths below the package, which the
/// build script renders from the public API's document.
const RPC: &[(&str, &str)] = &include!(concat!(env!("OUT_DIR"), "/python.rs"));

/// The variable that names where Python imports from.
pub const SEARCH_PATH: &str = "PYTHONPATH";

/// The directory a search path names to import the package.
pub fn directory(state: &Path) -> PathBuf {
    state.join("python")
}

fn package(state: &Path) -> PathBuf {
    directory(state).join("shoal")
}

/// `search`, a `PYTHONPATH`, with the package's directory last, so a
/// package of the same name that it names first wins.
pub fn search_path(search: Option<&OsStr>, state: &Path) -> OsString {
    let directory = directory(state);
    let mut paths: Vec<PathBuf> = search
        .filter(|search| !search.is_empty())
        .map(|search| std::env::split_paths(search).collect())
        .unwrap_or_default();
    if !paths.contains(&directory) {
        paths.push(directory);
    }
    std::env::join_paths(paths).unwrap_or_else(|_| search.unwrap_or_default().to_owned())
}

/// Install the package this release embeds under `state`, where
/// [`directory`] names it.
pub fn install(state: &Path) -> io::Result<()> {
    let package = package(state);
    plan(&package)?.apply(&package)
}

/// What installing the package changes below `package`: the files that
/// differ from this release's, and the modules of another release. The
/// bytecode Python caches beside them stays: it reads a cache only beside
/// its source.
fn plan(package: &Path) -> io::Result<Installation> {
    let files: Vec<(&'static str, &'static str)> = (files::FILES.iter())
        .chain(RPC)
        .chain([&RELEASE])
        .copied()
        .collect();
    Installation::plan(package, &files, "py")
}

#[cfg(test)]
mod tests;
