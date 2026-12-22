use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
};

use crate::fsutil::embedded::Installation;

/// The modules of the package that the CLI generates from its commands, with
/// the runtime they call, by their paths below the package.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CommandModules(BTreeMap<String, String>);

impl CommandModules {
    pub fn new(modules: BTreeMap<String, String>) -> Self {
        Self(modules)
    }
}

/// The CLI's generator of its [`CommandModules`], which the daemon runs as
/// it starts.
pub type GenerateCommands = fn() -> anyhow::Result<CommandModules>;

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

/// Install the package under `state`, where [`directory`] names it: the
/// CLI's `commands` and the modules this release embeds.
pub fn install(state: &Path, commands: &CommandModules) -> io::Result<()> {
    let package = package(state);
    plan(&package, commands)?.apply(&package)
}

/// What installing the package changes below `package`: the files that
/// differ from `commands` or the modules this release embeds, and the
/// modules that neither holds, such as another release's. The
/// bytecode Python caches beside them stays: it reads a cache only beside
/// its source.
fn plan<'a>(package: &Path, commands: &'a CommandModules) -> io::Result<Installation<'a>> {
    let commands = (commands.0.iter()).map(|(path, text)| (path.as_str(), text.as_str()));
    let embedded = RPC.iter().chain([&RELEASE]).copied();
    let files: Vec<(&str, &str)> = commands.chain(embedded).collect();
    Installation::plan(package, &files, "py")
}

#[cfg(test)]
mod tests;
