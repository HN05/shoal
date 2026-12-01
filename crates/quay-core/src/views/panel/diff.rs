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

/// The new path of `diff --git a/<old> b/<new>`, either of which Git
/// quotes when it holds special characters.
fn new_path(paths: &str) -> String {
    if let Some(same) = same_path(paths) {
        return same;
    }
    let new = if paths.starts_with('"') {
        read_quoted(paths).and_then(|(_, rest)| rest.strip_prefix(' '))
    } else {
        (paths.find(" \"b/").or_else(|| paths.find(" b/"))).map(|at| &paths[at + 1..])
    };
    let new = path(new.unwrap_or(paths));
    new.strip_prefix("b/").map(str::to_owned).unwrap_or(new)
}

/// The path of `a/<path> b/<path>`, which names one path twice: Git leaves
/// spaces unquoted, so a path such as `a b/x` holds the separator itself.
fn same_path(paths: &str) -> Option<String> {
    let both = paths.strip_prefix("a/")?;
    let length = both.len().checked_sub(" b/".len())?;
    let half = length / 2;
    let (old, rest) = (both.get(..half)?, both.get(half..)?);
    (length % 2 == 0 && rest.strip_prefix(" b/")? == old).then(|| old.to_owned())
}

/// A path as a diff writes it: as it is, or quoted with C escapes and its
/// bytes in octal.
fn path(text: &str) -> String {
    match read_quoted(text) {
        Some((path, _)) => path,
        None => text.to_owned(),
    }
}

/// The quoted string `text` starts with, unescaped, and the text after it;
/// none unless `text` starts with a closed quote.
fn read_quoted(text: &str) -> Option<(String, &str)> {
    let mut bytes = Vec::new();
    let mut chars = text.strip_prefix('"')?.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '"' => {
                let rest = &text[1 + index + 1..];
                return Some((String::from_utf8_lossy(&bytes).into_owned(), rest));
            }
            '\\' => {
                let (_, escaped) = chars.next()?;
                let byte = match escaped {
                    'n' => b'\n',
                    't' => b'\t',
                    'r' => b'\r',
                    'a' => 0x07,
                    'b' => 0x08,
                    'f' => 0x0c,
                    'v' => 0x0b,
                    '0'..='7' => {
                        let mut value = escaped.to_digit(8)?;
                        for _ in 0..2 {
                            value = value * 8 + chars.next()?.1.to_digit(8)?;
                        }
                        u8::try_from(value).ok()?
                    }
                    other => {
                        bytes.extend(other.to_string().as_bytes());
                        continue;
                    }
                };
                bytes.push(byte);
            }
            c => bytes.extend(c.to_string().as_bytes()),
        }
    }
    None
}

/// Read a line of a file's header, before its first hunk.
fn read_file_header(file: &mut DiffFile, line: &str) {
    if let Some(old) = line.strip_prefix("rename from ") {
        file.old_path = Some(path(old));
    } else if let Some(new) = line.strip_prefix("rename to ") {
        file.path = path(new);
    } else if let Some(new) = line.strip_prefix("+++ ").filter(|new| *new != "/dev/null") {
        // Unlike the `diff --git` line, it names one path alone. Git ends an
        // unquoted path that holds a space with a tab.
        let new = path(new.strip_suffix('\t').unwrap_or(new));
        file.path = new.strip_prefix("b/").map(str::to_owned).unwrap_or(new);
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
