use std::path::{Path, PathBuf};

const CTRL_V: u8 = 0x16;
const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

/// The extensions of the image files a paste attaches.
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// What one read from the terminal is.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Read {
    /// Keys, which go to the session unchanged.
    Keys,
    /// Ctrl-V alone, as a control byte or a terminal's extended key
    /// report, which pastes the clipboard's image if it holds one.
    ClipboardPaste,
    /// A bracketed paste of this image file's path, as a terminal pastes a
    /// file dropped on it.
    FilePaste(PathBuf),
}

/// What `read` is, where `exists` says whether a path names a file.
pub(super) fn classify(read: &[u8], exists: impl Fn(&Path) -> bool) -> Read {
    if is_ctrl_v(read) {
        return Read::ClipboardPaste;
    }
    let pasted = (std::str::from_utf8(read).ok())
        .and_then(|read| read.strip_prefix(PASTE_START))
        .and_then(|read| read.strip_suffix(PASTE_END));
    match pasted.and_then(pasted_path) {
        Some(path) if is_image(&path) && exists(&path) => Read::FilePaste(path),
        _ => Read::Keys,
    }
}

/// Whether `read` is Ctrl-V alone: its control byte, or the key reports of
/// the kitty keyboard protocol or xterm's modifyOtherKeys, which a program
/// such as Codex turns on, with any release reported after the press.
fn is_ctrl_v(read: &[u8]) -> bool {
    if read == [CTRL_V] {
        return true;
    }
    let Some(reports) = key_reports(read) else {
        return false;
    };
    let mut events = reports.iter().map(ctrl_v_event);
    match events.next() {
        Some(Some(KeyEvent::Press)) => events.all(|event| event == Some(KeyEvent::Release)),
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyEvent {
    Press,
    Release,
}

/// The parameters and final byte of each control sequence `read` holds;
/// none when it holds anything else.
fn key_reports(read: &[u8]) -> Option<Vec<(&str, char)>> {
    let mut read = std::str::from_utf8(read).ok()?;
    let mut reports = Vec::new();
    while !read.is_empty() {
        let rest = read.strip_prefix("\x1b[")?;
        let end = rest.find(|character: char| ('\x40'..='\x7e').contains(&character))?;
        let last = rest[end..].chars().next()?;
        reports.push((&rest[..end], last));
        read = &rest[end + last.len_utf8()..];
    }
    Some(reports)
}

/// The event of Ctrl-V that a key report gives, with no modifier but
/// Control and the lock keys; none for any other report.
fn ctrl_v_event(&(parameters, last): &(&str, char)) -> Option<KeyEvent> {
    let fields: Vec<&str> = parameters.split(';').collect();
    let (modifiers, event) = match (last, fields.as_slice()) {
        // kitty: CSI code[:alternates] ; modifiers[:event] [; text] u
        ('u', [code, modifiers, ..]) if code.split(':').next() == Some("118") => {
            let mut parts = modifiers.split(':');
            (parts.next()?, parts.next().unwrap_or("1"))
        }
        // modifyOtherKeys: CSI 27 ; modifiers ; code ~
        ('~', ["27", modifiers, "118"]) => (*modifiers, "1"),
        _ => return None,
    };
    const CONTROL: u32 = 0b100;
    const LOCKS: u32 = 0b1100_0000;
    let held = modifiers.parse::<u32>().ok()?.checked_sub(1)?;
    if held & !LOCKS != CONTROL {
        return None;
    }
    match event {
        "1" | "2" => Some(KeyEvent::Press),
        "3" => Some(KeyEvent::Release),
        _ => None,
    }
}

/// The one absolute path `pasted` gives, quoted or backslash-escaped as
/// terminals give a dropped file's path.
fn pasted_path(pasted: &str) -> Option<PathBuf> {
    let pasted = pasted.trim();
    let path = match quoted(pasted, '\'') {
        Some(inner) => inner.replace("'\\''", "'"),
        None => match quoted(pasted, '"') {
            Some(inner) => unescaped(inner),
            None => unescaped(pasted),
        },
    };
    let path = PathBuf::from(path);
    path.is_absolute().then_some(path)
}

fn quoted(text: &str, quote: char) -> Option<&str> {
    text.strip_prefix(quote)?.strip_suffix(quote)
}

/// `text` with each backslash-escaped character in its place.
fn unescaped(text: &str) -> String {
    let mut unescaped = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => unescaped.extend(characters.next()),
            character => unescaped.push(character),
        }
    }
    unescaped
}

fn is_image(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|extension| {
        (IMAGE_EXTENSIONS.iter()).any(|image| extension.eq_ignore_ascii_case(image))
    })
}

#[cfg(test)]
mod tests;
