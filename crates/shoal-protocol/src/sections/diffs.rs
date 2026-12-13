use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A page of a patch's files, in the order the patch lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DiffPage {
    pub files: Vec<FilePatch>,
    /// How many files the patch changes in all.
    pub total: usize,
    /// The path after which the next page starts; none on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FilePatch {
    pub path: String,
    pub patch: String,
}

const FILE_HEADER: &str = "diff --git ";

impl DiffPage {
    /// At most `limit` files of the Git patch `patch`, those after the file
    /// `after` names.
    pub fn of(patch: &str, after: Option<&str>, limit: usize) -> Self {
        let files = files(patch);
        let start = match after {
            Some(after) => (files.iter())
                .position(|file| file.path == after)
                .map_or(files.len(), |at| at + 1),
            None => 0,
        };
        let shown: Vec<FilePatch> = files.iter().skip(start).take(limit).cloned().collect();
        let next = (start + shown.len() < files.len())
            .then(|| shown.last().map(|file| file.path.clone()))
            .flatten();
        Self {
            total: files.len(),
            files: shown,
            next,
        }
    }
}

/// Each file's part of `patch`, named by its path after the change.
fn files(patch: &str) -> Vec<FilePatch> {
    let mut files: Vec<FilePatch> = Vec::new();
    for line in patch.split_inclusive('\n') {
        match line.strip_prefix(FILE_HEADER) {
            Some(_) => files.push(FilePatch {
                path: String::new(),
                patch: line.to_owned(),
            }),
            None => match files.last_mut() {
                Some(file) => file.patch.push_str(line),
                None => continue,
            },
        }
    }
    for file in &mut files {
        file.path = path(&file.patch);
    }
    together(files)
}

/// One part per path, in the order the patch first names each: Git writes a
/// file that turned into a symlink at the same path as a deletion and an
/// addition, which a page shows together.
fn together(parts: Vec<FilePatch>) -> Vec<FilePatch> {
    let mut files: Vec<FilePatch> = Vec::new();
    for part in parts {
        match files.iter_mut().find(|file| file.path == part.path) {
            Some(file) => file.patch.push_str(&part.patch),
            None => files.push(part),
        }
    }
    files
}

/// The path a file's part of a patch names after the change: its `+++`
/// line, else for a deletion its `---` line, else its rename, else its
/// header, as Git quotes them.
fn path(patch: &str) -> String {
    let mut lines = patch.lines();
    let header = lines.next().and_then(|line| line.strip_prefix(FILE_HEADER));
    let mut old = None;
    for line in lines {
        if let Some(new) = line.strip_prefix("+++ ").map(label) {
            match new {
                "/dev/null" => return old.unwrap_or_default(),
                new => return without_prefix(&unquoted(new), "b/"),
            }
        }
        if let Some(gone) = line.strip_prefix("--- ").map(label) {
            old = Some(without_prefix(&unquoted(gone), "a/"));
        }
        if let Some(renamed) = line.strip_prefix("rename to ") {
            return unquoted(renamed);
        }
        if line.starts_with("@@") {
            break;
        }
    }
    header.map(header_path).unwrap_or_default()
}

/// The new path of a `diff --git a/<old> b/<new>` header without a rename,
/// where both paths are the same, quoted or not.
fn header_path(header: &str) -> String {
    if header.starts_with('"') {
        let (_, rest) = quoted_token(header);
        return without_prefix(&unquoted(rest.trim_start()), "b/");
    }
    // An unquoted header is `a/<path> b/<path>`, so a path holding ` b/`
    // still splits where both halves match.
    let half = header.len().saturating_sub(" b/".len() + "a/".len()) / 2;
    match (header.get(2..2 + half), header.get(2 + half..)) {
        (Some(old), Some(rest)) if rest.strip_prefix(" b/") == Some(old) => old.to_owned(),
        _ => header
            .rsplit_once(" b/")
            .map_or_else(|| header.to_owned(), |(_, new)| new.to_owned()),
    }
}

/// The file name of a `---` or `+++` line. Git ends the line with a tab
/// when the name holds a space, and quotes a name that holds a tab.
fn label(line: &str) -> &str {
    line.strip_suffix('\t').unwrap_or(line)
}

/// The first quoted token of `text` and what follows it.
fn quoted_token(text: &str) -> (&str, &str) {
    let mut escaped = false;
    for (at, character) in text.char_indices().skip(1) {
        match (escaped, character) {
            (false, '\\') => escaped = true,
            (false, '"') => return text.split_at(at + 1),
            _ => escaped = false,
        }
    }
    (text, "")
}

/// A path as Git writes it, unquoted where Git quoted it with C escapes
/// and octal bytes, as it does for a name with special or non-ASCII
/// characters.
fn unquoted(text: &str) -> String {
    let Some(inner) = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
    else {
        return text.to_owned();
    };
    let mut bytes = Vec::new();
    let mut characters = inner.bytes().peekable();
    while let Some(byte) = characters.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let Some(escaped) = characters.next() else {
            break;
        };
        bytes.push(match escaped {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'a' => 0x07,
            b'b' => 0x08,
            b'f' => 0x0c,
            b'v' => 0x0b,
            b'0'..=b'7' => {
                let mut value = u32::from(escaped - b'0');
                for _ in 0..2 {
                    match characters.peek() {
                        Some(digit @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(digit - b'0');
                            characters.next();
                        }
                        _ => break,
                    }
                }
                u8::try_from(value).unwrap_or(b'?')
            }
            other => other,
        });
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn without_prefix(path: &str, prefix: &str) -> String {
    path.strip_prefix(prefix).unwrap_or(path).to_owned()
}

#[cfg(test)]
mod tests;
