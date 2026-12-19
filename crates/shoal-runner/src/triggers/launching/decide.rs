use shoal_ids::space_ids::SpaceId;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};

use crate::time::UnixTime;

/// What a settled run keeps for its trigger: its key, until it expires,
/// and the space it started for its subject, by the subject's key.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub key: Option<(String, UnixTime)>,
    pub subject: Option<(String, SpaceId)>,
}

/// What `run` keeps of its launch's `key`, until it expires, and of the
/// launch's `subject`, when its trigger continues: a run that started or
/// continued a space keeps its key, and that space for its subject, since
/// a review request may continue in a new reviewer.
pub fn kept(
    run: &TriggerRun,
    (key, expires_at): (Option<String>, UnixTime),
    subject: Option<String>,
) -> Kept {
    let reached_space = matches!(run.outcome, RunOutcome::Started | RunOutcome::Continued);
    let reached = (run.space_id.clone()).filter(|_| reached_space);
    Kept {
        key: key.filter(|_| reached_space).map(|key| (key, expires_at)),
        subject: subject.zip(reached),
    }
}

#[cfg(test)]
mod tests;
