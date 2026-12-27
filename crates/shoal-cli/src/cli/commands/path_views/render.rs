use shoal_protocol::status_lines::{StatusLine, StatusLines};
use shoal_protocol::time::UnixTime;
use shoal_protocol::view_rows::names_one_section;
use shoal_selectors::Selector;

use super::table;
use crate::cli::{
    commands::{overview, view},
    output::{self, Palette, Style},
    status_lines,
};
use crate::client::entity_views::ViewRequest;
use crate::client::output::view::{Details, EntityView, SectionShown, SectionView, Views};

/// A page of entities, and where the next one starts.
pub(super) fn views(views: &Views, request: &ViewRequest, json: bool) {
    entities(&views.views, request, json);
    if let Some(next) = views.next {
        outln!(
            "{}",
            status_lines::more(views.views.len(), views.total, next)
        );
    }
}

/// Entities that show nothing but a line or properties each share one
/// table, and any other a block each. The content of the one section the
/// paths name shows alone.
pub(super) fn entities(views: &[EntityView], request: &ViewRequest, json: bool) {
    let palette = Palette::stdout(json);
    if names_one_section(&request.paths)
        && let [entity] = views
        && let [section] = entity.sections.as_slice()
    {
        print(&section_lines(section, entity.selector, None, palette));
        return;
    }
    let only = |shown: fn(&EntityView) -> bool| {
        (views.iter()).all(|view| view.details.is_none() && view.sections.is_empty() && shown(view))
    };
    if only(|view| view.fields.is_empty() && view.error.is_none()) {
        print(&status_lines::render(&lines(views), palette));
    } else if only(|view| view.line.is_none()) {
        print(&table::lines(
            views,
            &table::properties(&request.paths),
            palette,
        ));
    } else {
        blocks(views, palette, output::stdout_shows_emoji(json));
    }
}

fn print(lines: &[String]) {
    for line in lines {
        outln!("{line}");
    }
}

/// The status lines the views show.
fn lines(views: &[EntityView]) -> StatusLines {
    StatusLines {
        lines: views.iter().filter_map(status_line).collect(),
        total: views.len(),
        next: None,
        partial: Vec::new(),
    }
}

fn status_line(view: &EntityView) -> Option<StatusLine> {
    Some(StatusLine {
        selector: view.selector?,
        line: view.line.clone()?,
    })
}

fn blocks(views: &[EntityView], palette: Palette, emoji: bool) {
    for (index, entity) in views.iter().enumerate() {
        if index > 0 {
            outln!();
        }
        match &entity.details {
            Some(Details::Unread { error }) => {
                outln!("{}", unread_details(entity, error, palette));
            }
            Some(_) => view::render_entity(entity, palette, emoji),
            None => outln!("{}", heading(entity, palette)),
        }
        print(&member_lines(entity, palette));
    }
}

fn unread_details(view: &EntityView, error: &str, palette: Palette) -> String {
    format!("{}  {}", heading(view, palette), unread(error, palette))
}

fn heading(view: &EntityView, palette: Palette) -> String {
    match status_line(view) {
        Some(line) => status_lines::line(&line, palette),
        None => table::label(view),
    }
}

/// The entity's properties and one-line sections in rows, then the
/// content of each other section under its name.
fn member_lines(view: &EntityView, palette: Palette) -> Vec<String> {
    let mut rows: Vec<(String, String)> = (view.fields.iter())
        .map(|field| (field.property.path(), table::shown(field.value.as_ref())))
        .collect();
    if let Some(error) = &view.error {
        rows.push(("properties".to_owned(), unread(error, palette)));
    }
    let mut contents = Vec::new();
    for section in &view.sections {
        let name = section_name(section);
        match &section.shown {
            SectionShown::Summary(summary) => {
                let text = match summary {
                    Some(summary) => overview::summary_text(section.section, summary, palette),
                    None => "none".to_owned(),
                };
                rows.push((name, text));
            }
            SectionShown::Value(value) => rows.push((name, table::shown(value.as_ref()))),
            SectionShown::Unread { error } => rows.push((name, unread(error, palette))),
            SectionShown::Content(_) | SectionShown::Sessions(_) => {
                contents.push(format!("  {name}"));
                let own = format!("{}{name}", table::label(view));
                let lines = section_lines(section, view.selector, Some(&own), palette);
                contents.extend(lines.into_iter().map(|line| match line.is_empty() {
                    true => line,
                    false => format!("    {line}"),
                }));
            }
        }
    }
    let mut lines = overview::aligned(rows);
    lines.extend(contents);
    lines
}

fn section_name(section: &SectionView) -> String {
    let mut name = format!("/{}", section.section);
    if let Some(entry) = &section.entry {
        name = format!("{name}/{entry}");
    }
    match section.field {
        Some(field) => format!("{name}/{field}"),
        None => name,
    }
}

/// The lines `section` shows, which `own` names where it does not show
/// alone.
fn section_lines(
    section: &SectionView,
    selector: Option<Selector>,
    own: Option<&str>,
    palette: Palette,
) -> Vec<String> {
    match (&section.shown, selector) {
        (SectionShown::Content(content), _) => {
            overview::sections::lines(content, selector, own, palette)
        }
        (SectionShown::Sessions(sessions), Some(Selector::Space(number))) => {
            overview::sessions::lines(sessions, number, palette, UnixTime::now())
        }
        (SectionShown::Sessions(_), _) => Vec::new(),
        (SectionShown::Value(value), _) => vec![table::shown(value.as_ref())],
        (SectionShown::Summary(Some(summary)), _) => {
            vec![overview::summary_text(section.section, summary, palette)]
        }
        (SectionShown::Summary(None), _) => vec![format!("No {}.", section.section)],
        (SectionShown::Unread { error }, _) => vec![unread(error, palette)],
    }
}

fn unread(error: &str, palette: Palette) -> String {
    palette.paint(Style::Warning, format!("not read: {error}"))
}

#[cfg(test)]
mod tests;
