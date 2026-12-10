//! The mode a start takes, picked among those the daemon offers.
use anyhow::Result;
use shoal_protocol::launches::settling::ModeOption;

use super::{Entries, aligned, pick};
use crate::{
    cli::{
        context::Context,
        output::{Palette, Style},
    },
    config::modes::ModeName,
};

const MASTER: &str = "master";

/// The mode picked among `options`, whose first, the default, Enter keeps.
pub fn pick_mode(ctx: &Context, options: &[ModeOption]) -> Result<ModeName> {
    if let [only] = options {
        return Ok(only.name.clone());
    }
    let entries = mode_entries(options, Palette::picker());
    pick(ctx, "Mode> ", entries).map(ModeName::from)
}

/// The picker's entries for `options`, in their order, each with the space
/// it starts.
fn mode_entries(options: &[ModeOption], palette: Palette) -> Entries {
    let rows = (options.iter())
        .map(|option| {
            // Only a chat goes without a repository: a master session.
            let space = match (option.repository, option.worktree) {
                (true, true) => "workspace".to_owned(),
                (true, false) => "chat".to_owned(),
                (false, _) => MASTER.to_owned(),
            };
            [(option.name.to_string(), None), (space, Some(Style::Muted))]
        })
        .collect();
    let labels = aligned(rows, palette);
    (options.iter())
        .map(|option| option.name.to_string())
        .zip(labels)
        .collect()
}

#[cfg(test)]
mod tests;
