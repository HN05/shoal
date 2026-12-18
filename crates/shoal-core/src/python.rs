use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
};

use crate::fsutil::atomic::{Permissions, ReplaceOptions, replace_atomically};

mod files;
mod rpc_files;

/// The file beside the package that names its release, which the runtime
/// reads when what `shoal` prints does not read as the package expects.
const RELEASE: (&str, &str) = ("RELEASE", env!("CARGO_PKG_VERSION"));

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
    Installation::plan(&package)?.apply(&package)
}

/// What installing the package changes below its directory: the files that
/// differ from this release's, and the modules of another release.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Installation {
    write: Vec<(&'static str, &'static str)>,
    remove: Vec<PathBuf>,
}

impl Installation {
    /// Compare `package` with this release's files, changing nothing.
    pub fn plan(package: &Path) -> io::Result<Self> {
        let embedded = || files::FILES.iter().chain(&rpc_files::RPC_FILES);
        let mut write = Vec::new();
        for (file, text) in embedded().chain([&RELEASE]) {
            if installed(&package.join(file))?.as_deref() != Some(text.as_bytes()) {
                write.push((*file, *text));
            }
        }
        let known: BTreeSet<&str> = embedded().map(|(file, _)| *file).collect();
        let remove = (modules(package)?.into_iter())
            .filter(|file| !known.contains(file.to_string_lossy().as_ref()))
            .map(|file| package.join(file))
            .collect();
        Ok(Self { write, remove })
    }

    pub fn is_empty(&self) -> bool {
        self.write.is_empty() && self.remove.is_empty()
    }

    /// Each file goes in place in one rename, so a process that imports the
    /// package meanwhile reads either release's file whole.
    pub fn apply(self, package: &Path) -> io::Result<()> {
        for (file, text) in self.write {
            let path = package.join(file);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let options = ReplaceOptions {
                permissions: Permissions::Mode(0o644),
                sync: false,
            };
            replace_atomically(&path, text.as_bytes(), options)?;
        }
        for path in self.remove {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The bytes of an installed file, compared as bytes so that a file broken
/// into another encoding is replaced rather than refused.
fn installed(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The Python modules below `package`, by their paths there. The bytecode
/// Python caches beside them stays: it reads a cache only beside its source.
fn modules(package: &Path) -> io::Result<Vec<PathBuf>> {
    let mut modules = Vec::new();
    let mut pending = vec![package.to_owned()];
    while let Some(directory) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension() == Some(OsStr::new("py"))
                && let Ok(relative) = path.strip_prefix(package)
            {
                modules.push(relative.to_owned());
            }
        }
    }
    Ok(modules)
}

#[cfg(test)]
mod tests;
