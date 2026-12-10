//! Picking the skill source that `shoal skill add` or `rm` changes, among
//! those the daemon offers.
use anyhow::{Result, ensure};

use super::{Entries, can_pick, pick};
use crate::cli::context::Context;

/// The source of `sources` the user picks; without a terminal, a refusal
/// that names them.
pub fn pick_skill_source(ctx: &Context, sources: &[String]) -> Result<String> {
    ensure!(
        can_pick(ctx),
        "several skill sources could take the change: {}; pass --source, or set [machine.skills] default_source",
        sources.join(", ")
    );
    let entries: Entries = (sources.iter())
        .map(|source| (source.clone(), source.clone()))
        .collect();
    pick(ctx, "Skill source", entries)
}
