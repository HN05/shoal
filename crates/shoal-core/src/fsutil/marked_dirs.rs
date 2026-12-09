use std::{fs, io, path::Path};

use super::read_optional;

pub const OWNER_MARKER: &str = "owner";

/// An existing directory, even one appearing meanwhile, is never claimed.
pub fn create_marked_dir(root: &Path, owner: &str) -> io::Result<()> {
    let parent = root.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(parent)?;
    // Creators in any process take turns on the parent, so none finds a
    // directory another has created but not yet marked.
    let creating = fs::File::open(parent)?;
    creating.lock()?;
    match fs::create_dir(root) {
        Ok(()) => fs::write(root.join(OWNER_MARKER), format!("{owner}\n")),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

pub(crate) fn marked_owner(root: &Path) -> Option<String> {
    fs::symlink_metadata(root)
        .ok()
        .filter(|metadata| metadata.is_dir())?;
    let marked = read_optional(&root.join(OWNER_MARKER)).ok()??;
    Some(marked.trim_end().to_owned())
}

/// A real directory, so nothing Shoal creates or deletes there is reached
/// through a symlink or belongs to anyone else.
pub(crate) fn is_marked_dir(root: &Path, owner: &str) -> bool {
    check_marked_dir(root, owner).unwrap_or(false)
}

pub fn check_marked_dir(root: &Path, owner: &str) -> io::Result<bool> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    Ok(read_optional(&root.join(OWNER_MARKER))?.is_some_and(|marked| marked.trim_end() == owner))
}

#[cfg(test)]
mod tests;
