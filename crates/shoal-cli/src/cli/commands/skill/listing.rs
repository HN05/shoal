use shoal_protocol::skills::{SkillListing, SkillOrigin, SkillStatus, SourceStatus};

use crate::{
    cli::{
        output::{Palette, Style},
        ui::{self, Cell},
    },
    time::UnixTime,
};

pub(super) fn lines(listing: &SkillListing, palette: Palette, now: UnixTime) -> Vec<String> {
    let mut lines = vec![palette.paint(Style::Heading, "Sources")];
    if listing.sources.is_empty() {
        lines.push("  None configured".to_owned());
    }
    let sources = listing.sources.iter().map(|source| source_row(source, now));
    lines.extend(indented(ui::aligned(sources.collect(), palette)));
    let instructions: Vec<[Cell; 3]> = (listing.sources.iter())
        .filter_map(instructions_row)
        .collect();
    if !instructions.is_empty() {
        lines.push(palette.paint(Style::Heading, "Instructions"));
        lines.extend(indented(ui::aligned(instructions, palette)));
    }
    lines.push(palette.paint(Style::Heading, "Skills"));
    if listing.skills.is_empty() {
        lines.push("  None installed".to_owned());
    }
    let skills = listing.skills.iter().map(skill_row);
    lines.extend(indented(ui::aligned(skills.collect(), palette)));
    lines
}

fn source_row(source: &SourceStatus, now: UnixTime) -> [Cell; 5] {
    let kinds: Vec<String> = source.kinds.iter().map(ToString::to_string).collect();
    let fetched =
        (source.last_fetch).map_or_else(String::new, |at| format!("fetched {}", at.local_ago(now)));
    let error = (source.error.as_ref()).map_or_else(String::new, |error| format!("error: {error}"));
    [
        (source.name.clone(), Some(Style::Heading)),
        (source.location.clone(), None),
        (kinds.join(", "), Some(Style::Muted)),
        (fetched, Some(Style::Muted)),
        (error, Some(Style::Error)),
    ]
}

fn instructions_row(source: &SourceStatus) -> Option<[Cell; 3]> {
    let instructions = source.instructions.as_ref()?;
    let tools = if instructions.tools.is_empty() {
        "in no tool's file".to_owned()
    } else {
        format!("in {}", instructions.tools.join(", "))
    };
    let unused: Vec<String> = (instructions.unused.iter())
        .map(|file| format!("{file}.md"))
        .collect();
    let unused = match unused.is_empty() {
        true => String::new(),
        false => format!("unused: {}", unused.join(", ")),
    };
    Some([
        (source.name.clone(), Some(Style::Heading)),
        (tools, None),
        (unused, Some(Style::Warning)),
    ])
}

fn skill_row(skill: &SkillStatus) -> [Cell; 3] {
    let (origin, style) = match &skill.origin {
        SkillOrigin::Shoal => ("shoal".to_owned(), Style::Muted),
        SkillOrigin::Source { source } => (format!("source {source}"), Style::Muted),
        SkillOrigin::KeptFromUnreadableSource => {
            ("kept from an unreadable source".to_owned(), Style::Warning)
        }
        SkillOrigin::Local => ("local".to_owned(), Style::Muted),
        SkillOrigin::Clash { sources, built_in } => {
            let built_in = if *built_in { "shoal, " } else { "" };
            let named = format!("clash: {built_in}{}", sources.join(", "));
            (named, Style::Error)
        }
    };
    [
        (skill.name.clone(), Some(Style::Heading)),
        (origin, Some(style)),
        (skill.tools.join(", "), None),
    ]
}

fn indented(rows: Vec<String>) -> impl Iterator<Item = String> {
    rows.into_iter().map(|row| format!("  {row}"))
}

#[cfg(test)]
mod tests;
