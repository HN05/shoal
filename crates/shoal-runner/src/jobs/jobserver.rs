use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_core::{config::repo::CONTAINER_LABEL, jobserver::fifo_flags, tmp_dirs::Layout};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::in_workspace_containers;

const VARIABLE: &str = "CARGO_MAKEFLAGS";

const FIFO: &str = "shoal-jobserver";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Eligibility {
    pub memory_read: bool,
    pub estimate_known: bool,
    pub fifo_readable: bool,
}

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

/// Clients split the flags at whitespace, and a space's ID holds none.
pub(super) fn fifo_readable(layout: &Layout) -> bool {
    fifo_flags(&layout.root().join(FIFO)).is_some()
}

/// A workspace's containers mount the space's own temporary directory, whatever
/// `[env]` sets `TMPDIR` to.
pub(super) fn fifo(layout: &Layout, space: &SpaceId) -> Result<Option<PathBuf>> {
    if !fifo_readable(layout) {
        return Ok(None);
    }
    Ok(Some(layout.prepare(space)?.join(FIFO)))
}

/// Only `CARGO_MAKEFLAGS` names the fifo, as `docs/design/runner.md` explains.
pub(super) fn variable(fifo: &Path) -> Option<(String, String)> {
    Some((VARIABLE.to_owned(), fifo_flags(fifo)?))
}

#[cfg(test)]
mod tests;
