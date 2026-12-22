//! Commits copied byte for byte apart from their tree and parent, so a copy
//! has the same ID wherever it is made. Git's own commands would take the
//! committer, the time and a signature from the machine that runs them.
use anyhow::{Context, Result};
use shoal_refs::CommitId;

use super::Objects;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RecordedCommit {
    pub(super) tree: String,
    pub(super) parent: Option<CommitId>,
    author: Vec<u8>,
    committer: Vec<u8>,
    encoding: Option<Vec<u8>>,
    message: Vec<u8>,
}

impl RecordedCommit {
    pub(super) async fn read(objects: &Objects, commit: &CommitId) -> Result<Self> {
        let mut command = objects.git();
        command.args(["cat-file", "commit", commit.as_str()]);
        let object = crate::bounded(command).checked().await?.stdout;
        parsed(&object).with_context(|| format!("read commit {commit}"))
    }

    /// The commit with `message`, which is UTF-8 whatever encoding the
    /// commit named.
    pub(super) fn with_message(self, message: Vec<u8>) -> Self {
        Self {
            encoding: None,
            message,
            ..self
        }
    }

    /// Writes the commit with `tree` on `parent`, unsigned.
    pub(super) async fn copy(
        &self,
        objects: &Objects,
        tree: &str,
        parent: &CommitId,
    ) -> Result<CommitId> {
        let mut command = objects.git();
        command.args(["hash-object", "-t", "commit", "-w", "--stdin"]);
        let object = self.object(tree, parent);
        let id = crate::bounded(command).input(object).output().await;
        Ok(id.context("write the replayed commit")?.trim().into())
    }

    fn object(&self, tree: &str, parent: &CommitId) -> Vec<u8> {
        let mut object = format!("tree {tree}\nparent {parent}\n").into_bytes();
        let headers = [
            (&b"author"[..], Some(&self.author)),
            (b"committer", Some(&self.committer)),
            (b"encoding", self.encoding.as_ref()),
        ];
        for (name, value) in headers {
            if let Some(value) = value {
                object.extend([name, b" ", value, b"\n"].concat());
            }
        }
        object.push(b'\n');
        object.extend(&self.message);
        object
    }
}

/// Reads a commit object as `git cat-file commit` prints it. Headers other
/// than these, such as signatures, are left out.
fn parsed(object: &[u8]) -> Result<RecordedCommit> {
    let split = (object.windows(2).position(|pair| pair == b"\n\n"))
        .context("the commit has no message separator")?;
    let (headers, message) = (&object[..split], &object[split + 2..]);
    let header = |name: &[u8]| {
        headers
            .split(|&byte| byte == b'\n')
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(b" "))
            .map(<[u8]>::to_vec)
    };
    let text = |value: Vec<u8>| String::from_utf8(value).context("the commit names a non-UTF-8 ID");
    Ok(RecordedCommit {
        tree: text(header(b"tree").context("the commit has no tree")?)?,
        parent: header(b"parent").map(text).transpose()?.map(CommitId::from),
        author: header(b"author").context("the commit has no author")?,
        committer: header(b"committer").context("the commit has no committer")?,
        encoding: header(b"encoding"),
        message: message.to_vec(),
    })
}

#[cfg(test)]
mod tests;
