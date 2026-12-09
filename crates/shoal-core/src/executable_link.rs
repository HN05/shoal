//! Commands an agent's environment keeps for its whole run start Shoal through
//! this link, so they reach Shoal after its install moves.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn path(state: &Path) -> PathBuf {
    state.join("bin").join("shoal")
}

/// The link names the path this process started through, such as an
/// installation symlink, rather than the file there, so it follows an upgrade
/// in place too.
pub fn point(state: &Path) -> io::Result<()> {
    let target = match crate::installed::started().path() {
        Some(path) => path.to_owned(),
        None => crate::process::executable::invoked_executable()?,
    };
    aim(&path(state), &target)
}

/// A process started through the link keeps the installation it names instead
/// of pointing the link at itself.
fn aim(link: &Path, target: &Path) -> io::Result<()> {
    if names(target, link) {
        return Ok(());
    }
    replace(link, target)
}

fn names(path: &Path, link: &Path) -> bool {
    let resolved = |path: &Path| {
        let directory = fs::canonicalize(path.parent()?).ok()?;
        Some(directory.join(path.file_name()?))
    };
    path == link || resolved(path).is_some_and(|path| Some(path) == resolved(link))
}

/// The link is replaced in one rename, so a command never finds it missing.
fn replace(link: &Path, target: &Path) -> io::Result<()> {
    let directory = link.parent().expect("the link is inside a directory");
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!(".shoal-{}", std::process::id()));
    match fs::remove_file(&temporary) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    std::os::unix::fs::symlink(target, &temporary)?;
    fs::rename(&temporary, link)
}

#[cfg(test)]
mod tests;
