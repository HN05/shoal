//! The registered repositories of the hub's machines, one row per
//! repository, this machine's first.
use anyhow::Result;
use shoal_protocol::hub::repository_listing::RepositoryEntry as Entry;

use crate::cli::{
    args::repository::RepoLsArgs,
    context::CommandContext,
    leaf::LeafCommand,
    output::{Palette, Style},
    ui,
};

impl LeafCommand for RepoLsArgs {
    const PATH: &'static [&'static str] = &["repo", "ls"];
    type Output = Vec<Entry>;
}

pub(super) async fn list(ctx: &CommandContext<RepoLsArgs>) -> Result<i32> {
    let listing = crate::client::repositories::listing(&ctx.paths).await?;
    if let Some(left_out) = &listing.left_out {
        eprintln!("warning: the other machines' repositories are left out: {left_out}");
    }
    let here = listing.machine.as_deref().unwrap_or("this machine");
    ctx.show(listing.entries, |entries| {
        let palette = Palette::stdout(ctx.json);
        for entry in entries {
            outln!("{}", row(entry, here, palette));
        }
    })?;
    Ok(0)
}

/// `entry`'s row: its name and source, the machines that register it,
/// `here` first, where another machine does, and whether it is shared.
fn row(entry: &Entry, here: &str, palette: Palette) -> String {
    let mut row = label(entry, palette);
    if let Some(machines) = machines(entry, here) {
        row = format!("{row}  {}", palette.paint(Style::Muted, machines));
    }
    if shared(entry) {
        row = format!("{row}  {}", palette.paint(Style::Muted, "shared"));
    }
    row
}

/// The name and source of `entry`'s registration here, or else of another
/// machine's.
fn label(entry: &Entry, palette: Palette) -> String {
    match (&entry.here, entry.elsewhere.first()) {
        (Some(repository), _) => ui::repository_label(repository, palette),
        (None, Some(other)) => format!(
            "{}  {}",
            palette.paint(Style::Heading, other.name()),
            palette.paint(Style::Muted, other.source()),
        ),
        (None, None) => String::new(),
    }
}

/// The machines that register `entry`, `here` first, where another machine
/// does.
fn machines(entry: &Entry, here: &str) -> Option<String> {
    if entry.elsewhere.is_empty() {
        return None;
    }
    let machines: Vec<&str> = (entry.here.iter().map(|_| here))
        .chain(entry.elsewhere.iter().map(|other| other.machine.as_str()))
        .collect();
    Some(format!("on {}", machines.join(", ")))
}

/// Whether `entry` is shared: as this machine's registration says, or, where
/// this machine has none, as any other machine's does.
fn shared(entry: &Entry) -> bool {
    match &entry.here {
        Some(repository) => repository.shared_url.is_some(),
        None => (entry.elsewhere.iter()).any(|other| other.registered.shared),
    }
}

#[cfg(test)]
mod tests;
