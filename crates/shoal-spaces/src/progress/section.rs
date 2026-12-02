//! The sections Shoal keeps at the end of an item's body, each between two
//! markers, and the progress section of draft PRs. A section is Shoal's, so
//! an update replaces what anyone wrote between its markers; the rest of
//! the body stays as it was, byte for byte.
use shoal_protocol::progress::{Progress, RecordedBlocker};

/// The two lines that open and close one kind of section.
pub struct Markers {
    pub start: &'static str,
    pub end: &'static str,
}

/// The progress section of draft PRs.
pub const PROGRESS: Markers = Markers {
    start: "<!-- shoal:progress -->",
    end: "<!-- /shoal:progress -->",
};

const SEPARATOR: &str = "\n\n";

pub fn render(progress: &Progress) -> String {
    let mut lines = vec![PROGRESS.start.to_owned()];
    if let Some(status) = &progress.status {
        lines.push(format!("**Status:** {}", escaped(status)));
    }
    for blocker in &progress.blockers {
        lines.push(format!("**Blocked by** {}", blocked_by(blocker)));
    }
    let heading = progress.status.is_some() || !progress.blockers.is_empty();
    if heading && !progress.steps.is_empty() {
        lines.push(String::new());
    }
    for step in &progress.steps {
        let check = if step.done { "x" } else { " " };
        lines.push(format!("- [{check}] {}", escaped(&step.name)));
        for blocker in &step.blockers {
            lines.push(format!("  - Blocked by {}", blocked_by(blocker)));
        }
    }
    lines.push(PROGRESS.end.to_owned());
    lines.join("\n")
}

fn blocked_by(blocker: &RecordedBlocker) -> String {
    escaped(&format!("{}: {}", blocker.cause(), blocker.reason))
}

/// Keeps `text` from ending a section early or opening another.
pub fn escaped(text: &str) -> String {
    text.replace("<!--", "&lt;!--")
}

impl Markers {
    /// Adds the section at the end when `body` has none. `None` removes it.
    pub fn with_section(&self, body: &str, section: Option<&str>) -> String {
        let (before, after) = match self.find(body) {
            Some(range) => (
                body[..range.start]
                    .strip_suffix(SEPARATOR)
                    .unwrap_or(&body[..range.start]),
                &body[range.end..],
            ),
            None => (body, ""),
        };
        let Some(section) = section else {
            return format!("{before}{after}");
        };
        let separator = if before.is_empty() { "" } else { SEPARATOR };
        format!("{before}{separator}{section}{after}")
    }

    /// What lies between the markers of the section of `body`; none
    /// without one.
    pub fn contents<'a>(&self, body: &'a str) -> Option<&'a str> {
        let range = self.find(body)?;
        let section = &body[range];
        Some(&section[self.start.len()..section.len() - self.end.len()])
    }

    /// From the start marker to the end of the end marker. Takes the last
    /// start marker outside a fenced code block, since Shoal appends its
    /// section last and a description may quote the markers.
    fn find(&self, body: &str) -> Option<std::ops::Range<usize>> {
        let start = (body.match_indices(self.start))
            .map(|(start, _)| start)
            .filter(|start| !in_code_block(&body[..*start]))
            .last()?;
        let end = start + body[start..].find(self.end)? + self.end.len();
        Some(start..end)
    }
}

/// True after an odd number of lines that open or close a fenced code
/// block.
fn in_code_block(before: &str) -> bool {
    let fences = (before.lines())
        .filter(|line| line.trim_start().starts_with("```"))
        .count();
    fences % 2 == 1
}

#[cfg(test)]
mod tests;
