//! Tells the user once of each kind of trouble a repository's rounds have
//! met for a grace period: failing, or going on without PRs they could not
//! read.
use std::time::Instant;

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge_types::numbers::PullNumber;
use shoal_protocol::model::Repository;

use super::{
    Drive,
    lasting::{Kind, Met, Trouble},
    observe::{FailedRead, Landing},
    problems::tell_lasting,
};
use crate::{Links, daemon::Daemon};

impl Links {
    pub(super) async fn report_failing(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        drive: &Result<Drive>,
        now: Instant,
    ) {
        let met = failure(repository.display_name(), drive);
        let lasting = &self.merge_queue_failing;
        if tells(drive) {
            return tell_lasting((daemon, &self.store), repository, lasting, met, now).await;
        }
        if let Err(error) = lasting.note(&self.store, &repository.id, met, now).await {
            log!("merge queue of {}: {error:#}", repository.display_name());
        }
    }
}

/// A kind of trouble a round of a queue met, which the user hears of once.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Failing {
    Round,
    /// The round went on without this PR.
    Unread(u64),
    /// The round merged nothing, since it could not read this PR, which a
    /// landed batch has still to mark merged.
    Landing(u64),
}

impl Kind for Failing {
    fn cause(&self) -> String {
        match self {
            Self::Round => "round".to_owned(),
            Self::Unread(number) => format!("unread {}", PullNumber::new(*number).selector()),
            Self::Landing(number) => format!("landing {}", PullNumber::new(*number).selector()),
        }
    }
}

/// Whether this machine tells the user of what a round met. A standby
/// leaves the PRs it cannot read to the machine that drives the queue, so
/// the user hears of them once. One that hears of no such machine, as when
/// the hub is away, tells of them itself.
fn tells(drive: &Result<Drive>) -> bool {
    !matches!(
        drive,
        Ok(Drive::Standby {
            driven_elsewhere: true,
            ..
        })
    )
}

/// What a round of the queue of `name` met. A failed round tells nothing of
/// the PRs, and a stopped one nothing at all.
fn failure(name: &str, drive: &Result<Drive>) -> Met<Failing> {
    let unread = match drive {
        Err(error) => {
            return Met::Only(Trouble {
                kinds: vec![Failing::Round],
                message: format!(
                    "this machine's rounds of the merge queue of {name} keep failing: {error:#}"
                ),
            });
        }
        Ok(Drive::Driven { unread } | Drive::Standby { unread, .. }) => unread,
        Ok(Drive::Off | Drive::LeftToOthers) => return Met::All(None),
        // A stop, such as a refused step after the reads, ends no trouble.
        Ok(Drive::Stopped(_)) => return Met::Unknown,
    };
    let (landing, skipped): (Vec<_>, Vec<_>) =
        unread.iter().partition(|read| read.landing.is_some());
    let mut told = Vec::new();
    if let Some(held) = landing.first().and_then(|read| read.landing.as_ref()) {
        told.push(format!(
            "the merge queue of {name} merges nothing until it reads the PRs its landed \
             batch still has to mark merged: {}. {}",
            reads(&landing),
            way_out(held)
        ));
    }
    if !skipped.is_empty() {
        told.push(format!(
            "the merge queue of {name} goes on without the PRs it cannot read, and waits \
             while its batch holds one: {}",
            reads(&skipped)
        ));
    }
    let kinds = (unread.iter())
        .map(|read| match read.landing {
            Some(_) => Failing::Landing(read.number),
            None => Failing::Unread(read.number),
        })
        .collect();
    Met::All((!told.is_empty()).then(|| Trouble {
        kinds,
        message: told.join(". Also, "),
    }))
}

/// How the user lets the queue go on past a PR of `landing` gone for good.
fn way_out(landing: &Landing) -> String {
    let record = &landing.record;
    let delete = format!(
        "Should one be gone for good, deleting {record} on the forge lets the queue go on \
         without marking it"
    );
    if landing.open.is_empty() {
        return delete;
    }
    let open: Vec<String> = (landing.open.iter())
        .map(|number| PullNumber::new(*number).selector().to_string())
        .collect();
    format!(
        "{delete}, once {} of the same batch, whose changes landed too, is marked merged \
         or loses its label: the queue cannot tell that it landed while the record does \
         not verify",
        open.join(", ")
    )
}

/// Each of `reads` by its PR, with its error.
fn reads(reads: &[&FailedRead]) -> String {
    let reads: Vec<String> = (reads.iter())
        .map(|read| {
            let pr = PullNumber::new(read.number).selector();
            format!("{pr}: {}", read.error)
        })
        .collect();
    reads.join("; ")
}

#[cfg(test)]
mod tests;
