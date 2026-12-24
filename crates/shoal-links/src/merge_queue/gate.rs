//! Whether the reviews `shoal merge` asks of a queued PR clear its head, as
//! the machines of a network announce them, so that every machine decides
//! alike whichever holds the reviews.
use shoal_protocol::hub::polls::{GateAnnouncement, GateSource, GateVerdict};
use shoal_refs::CommitId;

/// What this machine has heard of the network's verdicts.
pub enum Hearing<'a> {
    /// This machine joined no network, so its own verdicts are all there
    /// are.
    Alone(Option<&'a GateAnnouncement>),
    /// This machine belongs to a network whose news has not reached it,
    /// as before its link's first roster or while the link is down.
    Unheard(Option<&'a GateAnnouncement>),
    /// What every connected machine, this one included, announces.
    Heard(&'a [Option<GateAnnouncement>]),
}

/// The verdicts on one PR that this machine has heard.
#[derive(Debug, PartialEq, Eq)]
pub struct Verdicts<'a> {
    verdicts: Vec<&'a GateVerdict>,
    /// Whether every machine that may hold the PR's reviews has worked its
    /// verdicts on the PR's queue out, so that a missing owner's verdict
    /// means there is no owner.
    complete: bool,
}

/// The verdicts on the PR at `pr`, in the queue `queue` names by forge host
/// and path.
pub fn verdicts<'a>(hearing: Hearing<'a>, queue: &str, pr: &str) -> Verdicts<'a> {
    let (announcements, complete): (Vec<Option<&GateAnnouncement>>, bool) = match hearing {
        Hearing::Alone(own) => (vec![own], true),
        Hearing::Unheard(own) => (vec![own], false),
        Hearing::Heard(all) => (all.iter().map(Option::as_ref).collect(), true),
    };
    let worked_out = |gates: &Option<&GateAnnouncement>| {
        gates.is_some_and(|gates| !gates.unread.iter().any(|unread| unread == queue))
    };
    Verdicts {
        complete: complete && announcements.iter().all(worked_out),
        verdicts: (announcements.into_iter().flatten())
            .flat_map(|gates| &gates.verdicts)
            .filter(|verdict| verdict.pr == pr)
            .collect(),
    }
}

/// The PR's owners decide when any machine announces one, and each must
/// clear `head`. Only a PR without an owner goes by its reviewers, each of
/// whom must clear it, and only once every machine's verdicts are heard: an
/// owner not heard yet may still hold it back. A PR nobody clears stays out
/// of the queue.
pub fn holds(verdicts: &Verdicts<'_>, head: &CommitId) -> bool {
    let from = |source| (verdicts.verdicts.iter()).filter(move |verdict| verdict.source == source);
    let owners: Vec<&&GateVerdict> = from(GateSource::Owner).collect();
    let deciding = match (owners.is_empty(), verdicts.complete) {
        (false, _) => owners,
        (true, true) => from(GateSource::Reviewer).collect(),
        (true, false) => return false,
    };
    !deciding.is_empty()
        && (deciding.iter()).all(|verdict| verdict.cleared && verdict.head == *head)
}

#[cfg(test)]
mod tests;
