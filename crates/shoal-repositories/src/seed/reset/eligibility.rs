use super::Layout;
use anyhow::Result;
use shoal_protocol::cleanup::OutputSkip as Skip;
use std::path::Path;

pub(super) async fn check_outputs(
    layout: &Layout,
    root: &Path,
    paths: &[String],
) -> Result<Option<Skip>> {
    let untracked = shoal_git::seed::untracked_outputs(root, paths).await?;
    let fsid = filesystem(&layout.snapshot())?;
    for path in paths {
        super::super::ensure_no_symlink(root, path)?;
        let output = root.join(path);
        let existing = output
            .ancestors()
            .find(|p| p.symlink_metadata().is_ok())
            .unwrap_or(root);
        if let Some(reason) = ineligible(
            path,
            untracked.contains(path),
            filesystem(existing)? == fsid,
        ) {
            return Ok(Some(reason));
        }
    }
    Ok(None)
}

#[cfg(target_os = "linux")]
fn filesystem(path: &Path) -> Result<u64> {
    use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
    let metadata = statx(CWD, path, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::MNT_ID)?;
    if metadata.stx_mask & StatxFlags::MNT_ID.bits() != 0 {
        return Ok(metadata.stx_mnt_id);
    }
    Ok(rustix::fs::statvfs(path)?.f_fsid)
}

#[cfg(not(target_os = "linux"))]
fn filesystem(path: &Path) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(path.symlink_metadata()?.dev())
}

fn ineligible(path: &str, untracked: bool, same_filesystem: bool) -> Option<Skip> {
    if !untracked {
        Some(Skip::Tracked(path.into()))
    } else if !same_filesystem {
        Some(Skip::Filesystem(path.into()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
