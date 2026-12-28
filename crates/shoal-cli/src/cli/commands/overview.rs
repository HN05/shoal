use anyhow::Result;
use shoal_protocol::sections::{Overview, RelationSummary, Summary};
use shoal_protocol::time::UnixTime;
use shoal_selectors::{Kind, Section};

use crate::cli::output::{Palette, Style};

mod fields;
pub(super) mod sections;
pub(super) mod sessions;

/// The overview of the space `id` names, as a picker previews it. A space
/// another machine runs, or one gone since the picker listed it, says why.
pub(super) async fn preview(ctx: &crate::cli::context::Context, id: &str) -> Result<i32> {
    let space = shoal_protocol::space_names::SpaceSelector::id(&id.to_owned().into());
    let palette = Palette::picker();
    let shown = async {
        let located = crate::client::spaces::locate(&ctx.paths, space).await?;
        let selector = shoal_selectors::Selector::Space(located.number());
        crate::client::overviews::overview(&ctx.paths, selector, None, None).await
    };
    match shown.await {
        Ok(overview) => {
            for line in overview_lines(&overview, palette, UnixTime::now()) {
                outln!("{line}");
            }
        }
        Err(error) => outln!("{}", palette.paint(Style::Warning, format!("{error:#}"))),
    }
    Ok(0)
}

/// The entity's status line, then a line per field a space records, and
/// a line per relation and per section, each starting with the relative
/// selector that shows more, then a line per failure that kept several
/// sections unread.
pub(super) fn overview_lines(overview: &Overview, palette: Palette, now: UnixTime) -> Vec<String> {
    let mut rows = (overview.fields.as_deref())
        .map(|own| fields::rows(own, palette, now))
        .unwrap_or_default();
    rows.extend((overview.relations.iter()).map(|relation| {
        (
            format!("/{}", relation.step.prefix()),
            relation_text(relation),
        )
    }));
    rows.extend((overview.sections.iter()).map(|summary| {
        (
            format!("/{}", summary.section),
            summary_text(summary.section, &summary.summary, palette),
        )
    }));
    let mut lines = vec![crate::cli::status_lines::line(&overview.line, palette)];
    lines.extend(aligned(rows));
    lines.extend((overview.unread.iter()).map(|unread| {
        let sections = counted(unread.sections.len(), "section", "sections");
        let text = format!("{sections} not read: {}", unread.error);
        format!("  {}", palette.paint(Style::Warning, text))
    }));
    lines
}

/// The relations and sections that [`overview_lines`] lists or counts as
/// not read.
pub(super) fn listed_paths(overview: &Overview) -> Vec<String> {
    let relations = overview.relations.iter().map(|held| held.step.prefix());
    let sections = overview.sections.iter().map(|held| held.section);
    let unread = overview.unread.iter().flat_map(|failure| &failure.sections);
    let sections = sections.chain(unread.copied()).map(Section::word);
    (relations.chain(sections))
        .map(|path| format!("/{path}"))
        .collect()
}

/// A line per row, below the line that names their entity: what a row
/// names, then its text in a column.
pub(super) fn aligned(rows: Vec<(String, String)>) -> Vec<String> {
    let widths = rows.iter().map(|(name, _)| shoal_text::width(name));
    let width = widths.max().unwrap_or(0);
    (rows.into_iter())
        .map(|(name, text)| {
            let line = format!("  {}  {text}", shoal_text::pad(&name, width));
            line.trim_end().to_owned()
        })
        .collect()
}

fn relation_text(relation: &RelationSummary) -> String {
    let counted = counted(relation.total, relation.step.noun(), &plural(relation.step));
    match relation.noted {
        0 => counted,
        noted => format!("{counted}, {noted} {}", attention(relation.step)),
    }
}

/// What the members a relation notes need, by their kind.
fn attention(kind: Kind) -> &'static str {
    match kind {
        Kind::Space => "blocked or waiting",
        Kind::Thread => "waiting",
        Kind::Alert => "unread",
        Kind::Machine => "offline",
        Kind::Repository | Kind::Issue | Kind::Pr | Kind::Ci | Kind::Approval => "noted",
        Kind::Post | Kind::Review => "noted",
    }
}

pub(super) fn summary_text(section: Section, summary: &Summary, palette: Palette) -> String {
    match summary {
        Summary::Count { count, noted } => count_text(section, *count, *noted),
        Summary::Text { text } => text.clone(),
        Summary::Latest { entry } => super::log::entry_line(entry, palette),
        Summary::Unread { error, .. } => {
            palette.paint(Style::Warning, format!("not read: {error}"))
        }
    }
}

/// A section's count in its own words, with what its noted items are.
fn count_text(section: Section, count: usize, noted: usize) -> String {
    let (one, many, noted_as) = match section {
        Section::Blockers => ("blocker", "blockers", ""),
        Section::Conflicts => (
            "file changed on both sides",
            "files changed on both sides",
            "conflicting",
        ),
        Section::Edits => ("edit", "edits", "mixed"),
        Section::Checkpoints => ("checkpoint", "checkpoints", ""),
        Section::Files => ("attached file", "attached files", ""),
        Section::Leases
        | Section::Ports
        | Section::Sims
        | Section::Containers
        | Section::Resources
        | Section::Repos
        | Section::Secrets => ("lease", "leases", "awaiting approval"),
        Section::Catalog => ("entry", "entries", ""),
        Section::History => ("request", "requests", ""),
        Section::Sessions => ("session", "sessions", ""),
        Section::Usage => ("execution", "executions", "leftover processes"),
        Section::Config => ("config file", "config files", ""),
        _ => ("item", "items", "noted"),
    };
    let counted = counted(count, one, many);
    match noted {
        0 => counted,
        noted => format!("{counted}, {noted} {noted_as}"),
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

pub(super) fn plural(kind: Kind) -> String {
    match kind {
        Kind::Repository => "repositories".to_owned(),
        kind => format!("{}s", kind.noun()),
    }
}

#[cfg(test)]
mod tests;
