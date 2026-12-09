//! The registered repositories of the hub's machines, one row per
//! repository, this machine's first.
use anyhow::Result;
use shoal_protocol::hub::repository_listing::RepositoryEntry as Entry;
use shoal_selectors::Selector;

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
        for row in rows(entries, here, Palette::stdout(ctx.json)) {
            outln!("{row}");
        }
    })?;
    Ok(0)
}

/// A row for each of `entries`: its number, its name and source, the
/// machines that register it, `here` first, where another machine does,
/// and whether it is shared.
fn rows(entries: &[Entry], here: &str, palette: Palette) -> Vec<String> {
    let rows = (entries.iter()).map(|entry| {
        let (name, source) = label(entry);
        let shared = match shared(entry) {
            true => "shared".to_owned(),
            false => String::new(),
        };
        [
            (number(entry), Some(Style::Muted)),
            (name, Some(Style::Heading)),
            (source, Some(Style::Muted)),
            (
                machines(entry, here).unwrap_or_default(),
                Some(Style::Muted),
            ),
            (shared, Some(Style::Muted)),
        ]
    });
    ui::aligned(rows.collect(), palette)
}

/// `entry`'s number: its registration's here, else the one the hub gave
/// another machine's, which stands for its origin on every machine.
fn number(entry: &Entry) -> String {
    let here = (entry.here.as_ref()).map(|repository| repository.number);
    let elsewhere = entry.elsewhere.first().map(|other| other.registered.number);
    here.or(elsewhere)
        .map(|number| Selector::from(number).to_string())
        .unwrap_or_default()
}

/// The name and source of `entry`'s registration here, or else of another
/// machine's.
fn label(entry: &Entry) -> (String, String) {
    match (&entry.here, entry.elsewhere.first()) {
        (Some(repository), _) => (
            repository.display_name().to_owned(),
            repository.source.clone(),
        ),
        (None, Some(other)) => (other.name().to_owned(), other.source().to_owned()),
        (None, None) => Default::default(),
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
