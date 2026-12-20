//! Shoal's sections in a user instruction file, between markers that name
//! their source, and the user's own text around them.
use std::collections::BTreeMap;

use anyhow::{Result, bail};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Document {
    /// Each source's section with its marker lines.
    pub(crate) sections: BTreeMap<String, String>,
    /// Everything outside the sections.
    pub(crate) user: String,
}

enum Marker<'a> {
    Start(&'a str),
    End(&'a str),
}

pub(crate) fn section(source: &str, location: &str, text: &str) -> String {
    let text = text.trim_end_matches('\n');
    format!(
        "<!-- shoal:{source} start: managed by Shoal from {location}; edit there -->\n{text}\n<!-- shoal:{source} end -->\n"
    )
}

/// A marker without its partner leaves the file unread, since Shoal could
/// not tell its section from the user's text.
pub(crate) fn parse(text: &str) -> Result<Document> {
    let mut document = Document::default();
    let mut open: Option<(&str, String)> = None;
    let mut after_section = false;
    for line in text.split_inclusive('\n') {
        let marker = marker(line);
        if let Some((source, section)) = open.as_mut() {
            if matches!(marker, Some(Marker::Start(_))) {
                bail!("section {source} has no end marker");
            }
            section.push_str(line);
            if matches!(marker, Some(Marker::End(end)) if end == *source) {
                let (source, section) = open.take().unwrap_or_default();
                if document
                    .sections
                    .insert(source.to_owned(), section)
                    .is_some()
                {
                    bail!("section {source} appears twice");
                }
                after_section = true;
            }
            continue;
        }
        match marker {
            Some(Marker::Start(source)) => open = Some((source, line.to_owned())),
            Some(Marker::End(source)) => {
                bail!("the end marker of section {source} has no start marker")
            }
            None if after_section && line.trim_end_matches(['\n', '\r']).is_empty() => {}
            None => document.user.push_str(line),
        }
        after_section = false;
    }
    if let Some((source, _)) = open {
        bail!("section {source} has no end marker");
    }
    Ok(document)
}

/// The sections come first, in source-name order, each followed by a
/// blank line that `parse` takes back.
pub(crate) fn render(document: &Document) -> String {
    let mut parts: Vec<&str> = document.sections.values().map(String::as_str).collect();
    if !document.user.is_empty() {
        parts.push(&document.user);
    }
    parts.join("\n")
}

fn marker(line: &str) -> Option<Marker<'_>> {
    let inner = line
        .trim_end()
        .strip_prefix("<!-- shoal:")?
        .strip_suffix("-->")?
        .trim_end();
    let (source, rest) = inner.split_once(' ')?;
    shoal_protocol::validate::name("source", source).ok()?;
    if rest == "end" {
        Some(Marker::End(source))
    } else if rest == "start" || rest.starts_with("start:") {
        Some(Marker::Start(source))
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
