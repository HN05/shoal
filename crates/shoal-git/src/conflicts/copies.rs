use std::{collections::HashSet, path::Path};

use anyhow::Result;

/// A commit's change to one path as a rebase or cherry-pick keeps it under a
/// new ID: its author, author date and subject, and the lines it removed
/// and added there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Change {
    authorship: String,
    lines: String,
}

const RECORD: char = '\x1e';
const FORMAT: &str = "--format=tformat:%x1e%an%x1f%ae%x1f%at%x1f%s";

/// The changes the commits in `from..to` made to `path`, which merges
/// leave out.
pub async fn changes(repo: &Path, from: &str, to: &str, path: &str) -> Result<HashSet<Change>> {
    let range = format!("{from}..{to}");
    let pathspec = format!(":(top,literal){path}");
    let args = [
        "log",
        FORMAT,
        "--patch",
        "--unified=0",
        "--no-renames",
        "--no-ext-diff",
        "--no-color",
        &range,
        "--",
        &pathspec,
    ];
    Ok(parse(&crate::run_isolated(repo, &args).await?))
}

/// Each record is the formatted header on a line of its own, then the
/// commit's patch of the path. Without context lines, each hunk holds only
/// the lines it removes and adds.
fn parse(output: &str) -> HashSet<Change> {
    let records = output.split(RECORD).filter(|record| !record.is_empty());
    records
        .map(|record| {
            let (authorship, patch) = record.split_once('\n').unwrap_or((record, ""));
            Change {
                authorship: authorship.to_owned(),
                lines: changed_lines(patch),
            }
        })
        .collect()
}

fn changed_lines(patch: &str) -> String {
    let hunks = patch.lines().skip_while(|line| !line.starts_with("@@"));
    hunks
        .filter(|line| line.starts_with(['+', '-']))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `target`'s changes to a path hold each of `head`'s, as a rebase
/// merge of the branch leaves them. Two branches that pick the same number
/// in commits of their own still differ.
pub fn carried(head: &HashSet<Change>, target: &HashSet<Change>) -> bool {
    !head.is_empty() && head.is_subset(target)
}

#[cfg(test)]
mod tests;
