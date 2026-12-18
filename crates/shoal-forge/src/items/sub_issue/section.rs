//! The `## Sub-issues` section of a parent issue's body, which records the
//! issue hierarchy on forges without native sub-issues. Each list item
//! names one issue first: `#12`, `owner/repo#12` or the issue's URL.
use shoal_forge_types::{
    ForgeRepo,
    items::{link::LinkKind, reference::ItemRef},
};

const HEADING: &str = "Sub-issues";

/// The issues the section of `body` lists, each once; none without a
/// section.
pub(crate) fn listed(repo: &ForgeRepo, body: &str) -> Vec<ItemRef> {
    let mut issues: Vec<ItemRef> = Vec::new();
    let Some(section) = Section::of(body) else {
        return issues;
    };
    for line in &body.lines().collect::<Vec<_>>()[section.items()] {
        let Some(issue) = item(repo, line) else {
            continue;
        };
        if !issues.iter().any(|listed| same(listed, &issue)) {
            issues.push(issue);
        }
    }
    issues
}

/// Whether the section of `body` lists `issue`.
pub(crate) fn lists(repo: &ForgeRepo, body: &str, issue: &ItemRef) -> bool {
    listed(repo, body).iter().any(|listed| same(listed, issue))
}

/// `body` with `issue` listed in its section, which it gains at its end
/// when it has none; none where the section lists `issue` already.
pub(crate) fn with_issue(repo: &ForgeRepo, body: &str, issue: &ItemRef) -> Option<String> {
    if lists(repo, body, issue) {
        return None;
    }
    let line = format!("- {}", reference(repo, issue));
    let mut lines: Vec<&str> = body.lines().collect();
    let Some(section) = Section::of(body) else {
        let end = line_ending(body);
        let body = body.trim_end();
        let gap = if body.is_empty() { "" } else { "\n\n" };
        let added = format!("{gap}## {HEADING}\n\n{line}\n").replace('\n', end);
        return Some(format!("{body}{added}"));
    };
    let (at, first) = match section.last_item {
        Some(last) => (last + 1, false),
        None => (
            section.last_text(&lines).unwrap_or(section.heading) + 1,
            true,
        ),
    };
    lines.insert(at, &line);
    if first {
        lines.insert(at, "");
    }
    Some(join(body, &lines))
}

/// `body` without the list items of its section that name `issue`; none
/// where none does.
pub(crate) fn without_issue(repo: &ForgeRepo, body: &str, issue: &ItemRef) -> Option<String> {
    let section = Section::of(body)?;
    let lines: Vec<&str> = body.lines().collect();
    let items = section.items();
    let kept: Vec<&str> = (lines.iter().enumerate())
        .filter(|(at, line)| {
            !(items.contains(at) && item(repo, line).is_some_and(|named| same(&named, issue)))
        })
        .map(|(_, line)| *line)
        .collect();
    (kept.len() < lines.len()).then(|| join(body, &kept))
}

/// Where the section lies among a body's lines: its heading's line and
/// the line its next heading of the same or a higher level starts.
struct Section {
    heading: usize,
    end: usize,
    last_item: Option<usize>,
}

impl Section {
    fn of(body: &str) -> Option<Self> {
        let lines: Vec<&str> = body.lines().collect();
        let (heading, level) = (lines.iter().enumerate())
            .find_map(|(at, line)| Some((at, heading(line, HEADING)?)))?;
        let end = (lines.iter().enumerate().skip(heading + 1))
            .find(|(_, line)| heading_level(line).is_some_and(|other| other <= level))
            .map_or(lines.len(), |(at, _)| at);
        let last_item = (heading + 1..end)
            .rev()
            .find(|at| list_item(lines[*at]).is_some());
        Some(Self {
            heading,
            end,
            last_item,
        })
    }

    fn items(&self) -> std::ops::Range<usize> {
        self.heading + 1..self.end
    }

    /// The section's last line that is not blank, after which a first
    /// item goes so that Markdown does not read that text as part of it.
    fn last_text(&self, lines: &[&str]) -> Option<usize> {
        self.items().rev().find(|at| !lines[*at].trim().is_empty())
    }
}

/// The level of the Markdown heading `line` when its text is `text`, in
/// any letter case.
fn heading(line: &str, text: &str) -> Option<usize> {
    let level = heading_level(line)?;
    let title = line.trim_start()[level..]
        .trim()
        .trim_end_matches('#')
        .trim();
    title.eq_ignore_ascii_case(text).then_some(level)
}

fn heading_level(line: &str) -> Option<usize> {
    let line = line.trim_start();
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    let spaced = line[level..].starts_with([' ', '\t']) || line.len() == level;
    ((1..=6).contains(&level) && spaced).then_some(level)
}

/// The text of the list item `line` after its marker and any task box.
fn list_item(line: &str) -> Option<&str> {
    let text = after_marker(line.trim_start())?.trim_start();
    let unboxed = ["[ ]", "[x]", "[X]"]
        .iter()
        .find_map(|task| text.strip_prefix(task));
    Some(unboxed.unwrap_or(text).trim_start())
}

/// `line` after its bullet, such as `- `, or its number, such as `1. `.
fn after_marker(line: &str) -> Option<&str> {
    if let Some(text) = ["- ", "* ", "+ "]
        .iter()
        .find_map(|bullet| line.strip_prefix(bullet))
    {
        return Some(text);
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=9).contains(&digits) {
        return None;
    }
    let rest = &line[digits..];
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

/// The issue the list item `line` names first.
fn item(repo: &ForgeRepo, line: &str) -> Option<ItemRef> {
    let named = list_item(line)?.split_whitespace().next()?;
    let named = named.trim_end_matches([':', ',', '.', ';']);
    if let Ok(item) = named.parse::<ItemRef>() {
        return (item.kind() == LinkKind::Issue).then_some(item);
    }
    numbered_reference(repo, named)
}

/// The issue a short reference such as `#12`, `lib#12` or `group/lib#12`
/// names, as written in `repo`. GitLab names a project in the same group by
/// its name alone.
pub(crate) fn numbered_reference(repo: &ForgeRepo, named: &str) -> Option<ItemRef> {
    let (path, number) = named.rsplit_once('#')?;
    let number = number.parse().ok()?;
    let path = match (path, repo.path.rsplit_once('/')) {
        ("", _) => repo.path.clone(),
        (name, Some((group, _))) if !name.contains('/') => format!("{group}/{name}"),
        (path, _) => path.to_owned(),
    };
    let repository = ForgeRepo::on(repo.kind(), repo.host.clone(), &path, repo.web_scheme());
    ItemRef::numbered(&repository.ok()?, LinkKind::Issue, number).ok()
}

/// How a list item names `issue`: by number in `repo`, else by its URL.
fn reference(repo: &ForgeRepo, issue: &ItemRef) -> String {
    let own = issue.repository();
    let here =
        own.host.eq_ignore_ascii_case(&repo.host) && own.path.eq_ignore_ascii_case(&repo.path);
    match here {
        true => format!("#{}", issue.number().get()),
        false => issue.url().to_owned(),
    }
}

/// Forges match repository paths in any letter case.
pub(crate) fn same(a: &ItemRef, b: &ItemRef) -> bool {
    a.url().eq_ignore_ascii_case(b.url())
}

fn join(body: &str, lines: &[&str]) -> String {
    let end = line_ending(body);
    let mut joined = lines.join(end);
    if body.ends_with('\n') {
        joined.push_str(end);
    }
    joined
}

/// Browsers submit bodies with CRLF line endings, which a rewrite keeps so
/// the forge's history shows only the changed lines.
fn line_ending(body: &str) -> &'static str {
    match body.contains("\r\n") {
        true => "\r\n",
        false => "\n",
    }
}

#[cfg(test)]
mod tests;
