//! A tool's output that Claude Code kept in a file of its own, under the
//! session directory's `tool-results`, telling the file and the output's
//! first lines in the result instead.
use std::path::{Path, PathBuf};

use crate::{
    Body, INLINE,
    json::{Json, content},
};

const START: &str = "<persisted-output>";
const END: &str = "</persisted-output>";
const SAVED_TO: &str = "Full output saved to: ";
/// The line before the output's first lines, such as `Preview (first
/// 2KB):`.
const PREVIEW: &str = "Preview (first ";
const DIRECTORY: &str = "tool-results";

/// The output a result of the transcript `file` with content `output`
/// tells Claude Code kept apart, as a body by file; none for one it holds.
pub(super) fn output(file: &Path, output: &Json) -> Option<Body> {
    // A result that tells of a kept output is a short text.
    if output.raw().len() > 4 * INLINE || !output.raw().contains(START) {
        return None;
    }
    let text = content(Some(output)).text;
    let told = text.strip_prefix(START)?;
    let saved = told.split_once(SAVED_TO)?.1.lines().next()?;
    Some(Body::File {
        file: kept(file, Path::new(saved))?,
        head: head(told),
    })
}

/// `saved`, where Claude Code says it kept an output, as a file of the
/// session whose transcript, or a subagent's, is `file`; none for a file
/// elsewhere.
fn kept(file: &Path, saved: &Path) -> Option<PathBuf> {
    let directory = saved.parent()?;
    let session = session_directory(file);
    let same_session = directory.file_name()? == DIRECTORY
        && directory.parent()?.file_name() == session.file_name();
    let name = saved.file_name()?;
    same_session.then(|| session.join(DIRECTORY).join(name))
}

/// The directory beside the session's transcript that holds its other
/// files, for `file`, the transcript or a subagent's.
fn session_directory(file: &Path) -> PathBuf {
    let subagents = file
        .ancestors()
        .find(|ancestor| ancestor.file_name().is_some_and(|name| name == "subagents"));
    match subagents.and_then(Path::parent) {
        Some(directory) => directory.to_owned(),
        None => file.with_extension(""),
    }
}

/// The output's first lines that `told` gives after its preview's line.
fn head(told: &str) -> String {
    let preview = told
        .split_once(PREVIEW)
        .and_then(|(_, rest)| rest.split_once('\n'))
        .map_or("", |(_, preview)| preview);
    let preview = preview.trim_end();
    let preview = preview.strip_suffix(END).unwrap_or(preview).trim_end();
    preview
        .strip_suffix("...")
        .unwrap_or(preview)
        .trim_end()
        .to_owned()
}
