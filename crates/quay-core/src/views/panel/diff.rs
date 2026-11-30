//! A workspace's diff, read from the unified diff Git writes into files,
//! hunks and numbered lines.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffView {
    /// Such as `3 files, +10 −2`.
    pub summary: String,
    pub files: Vec<DiffFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffFile {
    pub path: String,
    /// The path before a rename.
    pub old_path: Option<String>,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hunk {
    /// The `@@` line.
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    /// Its number in the old file, unless it was added.
    pub old: Option<u32>,
    /// Its number in the new file, unless it was removed.
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

/// The files of the unified diff `text`.
pub(crate) fn parse(text: &str) -> DiffView {
    let mut files: Vec<DiffFile> = Vec::new();
    let mut numbers = (0, 0);
    for line in text.lines() {
        if let Some(paths) = line.strip_prefix("diff --git ") {
            files.push(DiffFile {
                path: new_path(paths),
                ..DiffFile::default()
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if let Some(header) = line.strip_prefix("@@") {
            numbers = hunk_start(header);
            file.hunks.push(Hunk {
                header: line.to_owned(),
                lines: Vec::new(),
            });
        } else if let Some(hunk) = file.hunks.last_mut() {
            if let Some(line) = numbered(line, &mut numbers) {
                match line.kind {
                    LineKind::Added => file.added += 1,
                    LineKind::Removed => file.removed += 1,
                    LineKind::Context => {}
                }
                hunk.lines.push(line);
            }
        } else {
            read_file_header(file, line);
        }
    }
    DiffView {
        summary: summary(&files),
        files,
    }
}

/// The new path of `diff --git a/<old> b/<new>`.
fn new_path(paths: &str) -> String {
    match paths.split_once(" b/") {
        Some((_, new)) => new.to_owned(),
        None => paths.to_owned(),
    }
}

/// Read a line of a file's header, before its first hunk.
fn read_file_header(file: &mut DiffFile, line: &str) {
    if let Some(old) = line.strip_prefix("rename from ") {
        file.old_path = Some(old.to_owned());
    } else if let Some(new) = line.strip_prefix("rename to ") {
        file.path = new.to_owned();
    } else if line.starts_with("Binary files ") {
        file.binary = true;
    }
}

/// The first old and new line numbers of the hunk whose header, after its
/// `@@`, is `header`, such as ` -3,7 +3,8 @@`.
fn hunk_start(header: &str) -> (u32, u32) {
    let start = |sign: char| {
        (header.split_whitespace())
            .find_map(|part| part.strip_prefix(sign))
            .and_then(|range| range.split(',').next())
            .and_then(|first| first.parse().ok())
            .unwrap_or(1)
    };
    (start('-'), start('+'))
}

/// The hunk line `line`, numbered from `numbers`, which it advances; none
/// for a note such as `\ No newline at end of file`.
fn numbered(line: &str, numbers: &mut (u32, u32)) -> Option<DiffLine> {
    let (old, new) = *numbers;
    let mut chars = line.chars();
    let (kind, old, new) = match chars.next() {
        Some('+') => {
            numbers.1 += 1;
            (LineKind::Added, None, Some(new))
        }
        Some('-') => {
            numbers.0 += 1;
            (LineKind::Removed, Some(old), None)
        }
        Some(' ') | None => {
            *numbers = (old + 1, new + 1);
            (LineKind::Context, Some(old), Some(new))
        }
        Some(_) => return None,
    };
    Some(DiffLine {
        kind,
        old,
        new,
        text: chars.as_str().to_owned(),
    })
}

fn summary(files: &[DiffFile]) -> String {
    let added: usize = files.iter().map(|file| file.added).sum();
    let removed: usize = files.iter().map(|file| file.removed).sum();
    let noun = if files.len() == 1 { "file" } else { "files" };
    format!("{} {noun}, +{added} −{removed}", files.len())
}

#[cfg(test)]
mod tests;
