//! Which CI jobs run under a jobserver the daemon grants, and how their
//! steps reach it. `docs/design/runner.md` says why only `CARGO_MAKEFLAGS`
//! names it.
use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_core::{config::repo::CONTAINER_LABEL, jobserver::fifo_flags, tmp_dirs::Layout};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::in_workspace_containers;

const VARIABLE: &str = "CARGO_MAKEFLAGS";

const FIFO: &str = "shoal-jobserver";

/// What decides whether a job runs under a jobserver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Eligibility {
    pub memory_read: bool,
    pub estimate_known: bool,
    /// Its steps can read the path of a fifo in its space's own temporary
    /// directory.
    pub fifo_readable: bool,
}

/// Whether a job of `labels` runs under a jobserver. Its steps must reach
/// Shoal, on the host or in a workspace's containers, and its fifo's path.
/// Memory protection must read memory to size its jobs, and its estimate
/// must say what a job costs.
pub(super) fn runs_under_jobserver(labels: &[String], eligibility: Eligibility) -> bool {
    let reaches_shoal =
        !labels.iter().any(|label| label == CONTAINER_LABEL) || in_workspace_containers(labels);
    let Eligibility {
        memory_read,
        estimate_known,
        fifo_readable,
    } = eligibility;
    reaches_shoal && memory_read && estimate_known && fifo_readable
}

/// Whether the steps of the jobs whose spaces' temporary directories
/// `layout` keeps can read their fifos' paths: clients split the flags at
/// whitespace, and a space's ID holds none.
pub(super) fn fifo_readable(layout: &Layout) -> bool {
    fifo_flags(&layout.root().join(FIFO)).is_some()
}

/// The fifo of the job in `space`, in the space's own temporary directory,
/// which Shoal makes for the space and a workspace's containers mount,
/// whatever `[env]` sets `TMPDIR` to; none where its steps could not read
/// the path.
pub(super) fn fifo(layout: &Layout, space: &SpaceId) -> Result<Option<PathBuf>> {
    if !fifo_readable(layout) {
        return Ok(None);
    }
    Ok(Some(layout.prepare(space)?.join(FIFO)))
}

/// The variable that names `fifo` to a job's steps.
pub(super) fn variable(fifo: &Path) -> Option<(String, String)> {
    Some((VARIABLE.to_owned(), fifo_flags(fifo)?))
}

#[cfg(test)]
mod tests;
