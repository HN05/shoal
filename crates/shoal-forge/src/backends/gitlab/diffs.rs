//! GitLab's diff of a merge request: its raw diffs, or on an instance
//! older than them, Git's format rebuilt from the files its diffs list.
use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::GitLab;
use crate::{
    items::{item::ItemSteps, pull_diff::PullDiffs},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{ForgeRepo, items::link::ItemKind, numbers::PullNumber};

const NOT_FOUND: u16 = 404;

impl PullDiffs for GitLab {
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<u8>> {
        let merge_request = repo.item_endpoint(ItemKind::Pr, number.get());
        let raw = Request::get(format!("{merge_request}/raw_diffs")).text();
        match repo
            .read_bytes_refusable(account, &raw, &[NOT_FOUND])
            .await?
        {
            Ok(diff) => Ok(diff),
            Err(_) => {
                let files = repo
                    .pages(account, &format!("{merge_request}/diffs"))
                    .await?;
                rebuilt(&files).map(String::into_bytes)
            }
        }
    }
}

/// The diff in Git's format of the changed `files` a merge request's
/// diffs list.
fn rebuilt(files: &[Value]) -> Result<String> {
    files
        .iter()
        .map(|file| ChangedFile::read(file).and_then(|file| file.diff()))
        .collect()
}

/// A changed file as a merge request's diffs list it.
struct ChangedFile<'a> {
    old_path: &'a str,
    new_path: &'a str,
    old_mode: &'a str,
    new_mode: &'a str,
    added: bool,
    deleted: bool,
    renamed: bool,
    /// Its hunks, without the file's header.
    hunks: &'a str,
    /// GitLab left its hunks out, as too large or collapsed.
    left_out: bool,
}

impl<'a> ChangedFile<'a> {
    fn read(file: &'a Value) -> Result<Self> {
        let text = |field: &str| {
            file[field]
                .as_str()
                .with_context(|| format!("a changed file has no {field}"))
        };
        let flag = |field: &str| file[field] == true;
        Ok(Self {
            old_path: text("old_path")?,
            new_path: text("new_path")?,
            old_mode: text("a_mode")?,
            new_mode: text("b_mode")?,
            added: flag("new_file"),
            deleted: flag("deleted_file"),
            renamed: flag("renamed_file"),
            hunks: file["diff"].as_str().unwrap_or_default(),
            left_out: flag("too_large") || flag("collapsed"),
        })
    }

    /// Its part of the diff: its header, then its hunks.
    fn diff(&self) -> Result<String> {
        ensure!(
            !self.lacks_hunks(),
            "GitLab lists {} without its hunks, so the diff cannot include its change",
            self.new_path
        );
        let mut diff = self.header();
        diff.push_str(&self.body());
        Ok(diff)
    }

    /// Whether GitLab left out hunks the file has: it says so, or an
    /// edited file, whose change only hunks can show, has none.
    fn lacks_hunks(&self) -> bool {
        let edited =
            !(self.added || self.deleted || self.renamed) && self.old_mode == self.new_mode;
        self.left_out || (edited && self.hunks.is_empty())
    }

    /// The lines Git writes before a file's hunks: the paths, and what
    /// happened to the file and its mode.
    fn header(&self) -> String {
        let (old, new) = (quoted(self.old_path), quoted(self.new_path));
        let mut header = format!(
            "diff --git {} {}\n",
            quoted(&format!("a/{}", self.old_path)),
            quoted(&format!("b/{}", self.new_path))
        );
        if self.added {
            header.push_str(&format!("new file mode {}\n", self.new_mode));
        } else if self.deleted {
            header.push_str(&format!("deleted file mode {}\n", self.old_mode));
        } else if self.old_mode != self.new_mode {
            header.push_str(&format!(
                "old mode {}\nnew mode {}\n",
                self.old_mode, self.new_mode
            ));
        }
        if self.renamed {
            header.push_str(&format!("rename from {old}\nrename to {new}\n"));
        }
        header
    }

    /// Its hunks under the lines that name each side's file. A file
    /// without hunks, such as an empty or a binary one, keeps what GitLab
    /// says of it.
    fn body(&self) -> String {
        let mut body = String::new();
        if self.hunks.starts_with("@@") {
            let old = match self.added {
                true => "/dev/null".to_owned(),
                false => quoted(&format!("a/{}", self.old_path)),
            };
            let new = match self.deleted {
                true => "/dev/null".to_owned(),
                false => quoted(&format!("b/{}", self.new_path)),
            };
            body.push_str(&format!("--- {old}\n+++ {new}\n"));
        }
        body.push_str(self.hunks);
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        body
    }
}

/// `path` as Git's default `core.quotePath` writes it in a diff's header,
/// in double quotes with C's escapes when it holds a byte Git quotes.
fn quoted(path: &str) -> String {
    let plain = |byte: u8| (0x20..0x7f).contains(&byte) && byte != b'"' && byte != b'\\';
    if path.bytes().all(plain) {
        return path.to_owned();
    }
    let mut quoted = String::from("\"");
    for byte in path.bytes() {
        match byte {
            b'"' => quoted.push_str("\\\""),
            b'\\' => quoted.push_str("\\\\"),
            b'\t' => quoted.push_str("\\t"),
            b'\n' => quoted.push_str("\\n"),
            b'\r' => quoted.push_str("\\r"),
            0x07 => quoted.push_str("\\a"),
            0x08 => quoted.push_str("\\b"),
            0x0b => quoted.push_str("\\v"),
            0x0c => quoted.push_str("\\f"),
            byte if plain(byte) => quoted.push(char::from(byte)),
            byte => quoted.push_str(&format!("\\{byte:03o}")),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests;
