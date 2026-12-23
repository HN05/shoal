//! Where the forge holds a batch and how its record reads. The record is a
//! commit on the candidate's tip whose message names the candidate's inputs,
//! so fetching it brings the tip too.
use anyhow::{Context, Result, bail, ensure};
use shoal_forge_types::items::action::MergeMethod;
use shoal_refs::{BranchName, CommitId};

use crate::merge_queue::snapshot::{RecordedPr, TipRecord};

const TITLE: &str = "Merge queue batch";

const QUEUE_BRANCHES: &str = "shoal/queue/";

/// The branch that holds the candidate in flight for `default_branch`.
pub fn queue_branch(default_branch: &BranchName) -> BranchName {
    BranchName::from(format!("{QUEUE_BRANCHES}{default_branch}"))
}

/// Whether `branch` is a merge queue's, which only the queue changes.
pub fn is_queue_branch(branch: &BranchName) -> bool {
    branch.as_str().starts_with(QUEUE_BRANCHES)
}

/// The ref of the record, outside `refs/heads` so that no forge lists it as
/// a branch or runs CI on it.
pub fn record_ref(default_branch: &BranchName) -> String {
    format!("refs/shoal/queue/{default_branch}")
}

/// A record as the forge holds it. The land rewrites it as `landing`, which
/// changes the record ref and so locks out a replacement decided before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRecord {
    pub record: TipRecord,
    pub landing: bool,
}

impl StoredRecord {
    pub fn message(&self) -> String {
        let record = &self.record;
        let mut message = format!(
            "{TITLE}\n\nbase {}\nmethod {}\nlanding {}\n",
            record.base,
            record.method,
            if self.landing { "yes" } else { "no" }
        );
        for pr in &record.prs {
            let text = serde_json::Value::from(pr.message.as_str());
            message += &format!("pr {} {} {} {text}\n", pr.number, pr.head, pr.last);
        }
        message
    }

    /// Reads the record whose commit sits on `tip` with `message`.
    pub fn parse(tip: CommitId, message: &str) -> Result<Self> {
        let body = (message.strip_prefix(TITLE))
            .and_then(|rest| rest.strip_prefix("\n\n"))
            .context("the commit is no merge queue batch record")?;
        let mut fields = Fields::default();
        for line in body.lines() {
            fields
                .take(line)
                .with_context(|| format!("read record line {line:?}"))?;
        }
        Ok(Self {
            record: TipRecord {
                tip,
                base: fields.base.context("the record names no base")?,
                method: fields.method.context("the record names no method")?,
                prs: fields.prs,
            },
            landing: fields
                .landing
                .context("the record does not say whether it lands")?,
        })
    }
}

#[derive(Default)]
struct Fields {
    base: Option<CommitId>,
    method: Option<MergeMethod>,
    landing: Option<bool>,
    prs: Vec<RecordedPr>,
}

impl Fields {
    fn take(&mut self, line: &str) -> Result<()> {
        let (key, value) = line.split_once(' ').context("the line has no value")?;
        match key {
            "base" => set(&mut self.base, CommitId::from(value)),
            "method" => set(&mut self.method, method(value)?),
            "landing" => set(&mut self.landing, landing(value)?),
            "pr" => {
                self.prs.push(recorded_pr(value)?);
                Ok(())
            }
            _ => bail!("unknown field {key}"),
        }
    }
}

fn set<T>(field: &mut Option<T>, value: T) -> Result<()> {
    ensure!(field.is_none(), "the field appears twice");
    *field = Some(value);
    Ok(())
}

/// The queue replays PRs only by rebase or squash, so a record that names
/// another method does not read.
fn method(value: &str) -> Result<MergeMethod> {
    let method = (MergeMethod::ALL.iter())
        .filter(|method| **method != MergeMethod::Merge)
        .find(|method| method.as_str() == value);
    method
        .copied()
        .with_context(|| format!("no merge queue replays by {value}"))
}

fn landing(value: &str) -> Result<bool> {
    match value {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => bail!("landing is {value:?}, not yes or no"),
    }
}

/// A PR's line holds its message as a JSON string, which keeps it on the
/// line whatever it holds.
fn recorded_pr(value: &str) -> Result<RecordedPr> {
    let mut parts = value.splitn(4, ' ');
    let mut part = || {
        parts
            .next()
            .context("a PR needs a number, a head, a last commit and a message")
    };
    let number = part()?.parse().context("read the PR's number")?;
    let (head, last) = (CommitId::from(part()?), CommitId::from(part()?));
    let message = serde_json::from_str(part()?).context("read the PR's message")?;
    Ok(RecordedPr {
        number,
        head,
        last,
        message,
    })
}

#[cfg(test)]
mod tests;
