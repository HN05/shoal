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

/// The mode picked among `options`, whose first, the default, Enter keeps.
pub fn pick_mode(ctx: &Context, options: &[ModeOption]) -> Result<ModeName> {
    if let [only] = options {
        return Ok(only.name.clone());
    }
    let entries = mode_entries(options, Palette::picker());
    pick(ctx, "Mode> ", entries).map(ModeName::from)
}

fn mode_entries(options: &[ModeOption], palette: Palette) -> Entries {
    let rows = (options.iter())
        .map(|option| {
            let place = match (option.repository, option.worktree) {
                (true, true) => "worktree",
                (true, false) => "checkout",
                (false, _) => "root_dir",
            };
            [
                (option.name.to_string(), None),
                (place.to_owned(), Some(Style::Muted)),
            ]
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
