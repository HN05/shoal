//! The hub's decisions over the CI jobs in its pool: how a machine's report
//! of a forge's waiting jobs changes what the pool keeps, and how long it
//! remembers a job it removed. Pure functions over what the report's
//! transaction read.
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::forge::items::reference::ItemRef;
use shoal_protocol::hub::{
    numbering::Revision,
    pool::{HeardRevision, JobReport},
};

use super::records::RunLinks;
use crate::time::UnixTime;

/// How long the pool remembers a job it removed, so a report polled before
/// the removal cannot add it back. A machine reports within a poll's time,
/// so this outlasts any report under way.
pub(crate) const REMEMBERED: Duration = Duration::from_secs(60 * 60);

/// A job the pool keeps of the report's repository.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub(crate) space: SpaceId,
    pub(crate) handle: String,
    /// The labels it runs on.
    pub(crate) labels: Vec<String>,
    /// The pool's revision of the latest report that listed it.
    pub(crate) seen_in: Revision,
    /// The machine it is granted to, if any.
    pub(crate) claimer: Option<MemberId>,
    /// The pool's revision that recorded its claimer holds it.
    pub(crate) recorded_in: Option<Revision>,
    /// The spaces each machine's latest report links its run to.
    pub(crate) links: BTreeMap<MemberId, RunLinks>,
}

/// A kept job's run links from a report on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Linked {
    pub(crate) space: SpaceId,
    /// The spaces each machine links the run to.
    pub(crate) links: BTreeMap<MemberId, RunLinks>,
    /// Their union, the spaces the run is for, through which a scope on any
    /// machine reaches the job, where it changed.
    pub(crate) spaces: Option<Vec<SpaceId>>,
}

/// What a report changes in the pool.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Merge {
    /// The handles of the jobs it knows that the pool neither keeps nor
    /// removed lately, which it adds, and of those it replaces.
    pub(crate) added: Vec<String>,
    /// The kept jobs no machine claims that the reporting machine queued
    /// itself: the pool drops each such row and adds the job again in that
    /// machine's space, as its claim.
    pub(crate) replaced: Vec<SpaceId>,
    /// The kept jobs it lists, which it saw at its poll.
    pub(crate) seen: Vec<SpaceId>,
    /// The kept jobs whose run the reporting machine links to other spaces
    /// than it did, each with its links from then on.
    pub(crate) linked: Vec<Linked>,
    /// The kept jobs it would list but leaves out, though it polled after
    /// the hub merged the report that last listed them: another runner took
    /// each, or its run was cancelled.
    pub(crate) removed: Vec<SpaceId>,
    /// The kept jobs the hub recorded as the reporting machine's before it
    /// polled, which the forge lists still or its poll could not list, and
    /// which it holds neither as a job nor as a claim: the claim went with a
    /// reply that never came, or a start that failed, so each waits in the
    /// pool again.
    pub(crate) released: Vec<SpaceId>,
    /// The spaces of the jobs the reporting machine queued itself that it
    /// drops, as another machine claims each, or the pool removed it
    /// lately. Every other job it queued itself stays its claim, in its
    /// space, so no other machine claims one that waits in its queue.
    pub(crate) dropped: Vec<SpaceId>,
}

/// What `sender`'s `report` changes in the pool, which keeps `kept` of its
/// repository and removed the jobs of `gone`'s handles lately. A report
/// undoes only what the pool recorded up to the revision its machine last
/// heard of before it polled, which came before its poll whatever the
/// clocks and the report's delivery. A report whose poll
/// asked for other labels than a job's could not list it, so it removes it
/// neither.
pub(crate) fn merge(
    (sender, report): (&MemberId, &JobReport),
    kept: &[Kept],
    gone: &HashSet<String>,
) -> Merge {
    let listed: HashSet<&str> = report.listed.iter().map(String::as_str).collect();
    let mut merge = Merge::default();
    for job in kept {
        if listed.contains(job.handle.as_str()) {
            merge.seen.push(job.space.clone());
        } else if polled_after(report, job.seen_in) && lists(&report.labels.names, &job.labels) {
            merge.removed.push(job.space.clone());
        }
    }
    let kept_handles: HashSet<&str> = kept.iter().map(|job| job.handle.as_str()).collect();
    merge.added = (report.jobs.iter())
        .map(|reported| reported.job.job.handle.as_str())
        .filter(|handle| !kept_handles.contains(handle) && !gone.contains(*handle))
        .map(str::to_owned)
        .collect();
    merge.linked = linked_spaces((sender, report), kept);
    merge.released = lost_grants((sender, report), kept, &listed);
    merge_own_copies(&mut merge, (sender, report), kept, gone);
    merge.added.sort();
    merge
}

/// The kept jobs of `kept` that `sender` recorded as its own, which
/// `report` lists among `listed` or could not list, but holds neither as a
/// job nor as a claim. One it could list but leaves out is gone, which its
/// removal settles. A grant
/// recorded since its poll is none: the report, which a timeout may have
/// left in flight, read the machine's claims before that grant.
fn lost_grants(
    (sender, report): (&MemberId, &JobReport),
    kept: &[Kept],
    listed: &HashSet<&str>,
) -> Vec<SpaceId> {
    let held: HashSet<&SpaceId> = (report.jobs.iter())
        .filter_map(|reported| reported.local.as_ref())
        .map(|local| &local.space)
        .chain(&report.claimed)
        .collect();
    (kept.iter())
        .filter(|job| job.claimer.as_ref() == Some(sender))
        .filter(|job| (job.recorded_in).is_some_and(|revision| polled_after(report, revision)))
        .filter(|job| {
            listed.contains(job.handle.as_str()) || !lists(&report.labels.names, &job.labels)
        })
        .filter(|job| !held.contains(&job.space))
        .map(|job| job.space.clone())
        .collect()
}

/// The kept jobs whose run links `sender`'s `report` gives, each with
/// `sender`'s links replaced by the report's, so a space that no longer
/// links the run reaches the job no more. A report whose machine had heard
/// of no later revision than the one that set `sender`'s links may be older
/// news, so it changes none.
fn linked_spaces((sender, report): (&MemberId, &JobReport), kept: &[Kept]) -> Vec<Linked> {
    let mut linked = Vec::new();
    for job in kept {
        let reported = (report.jobs.iter()).find(|reported| reported.job.job.handle == job.handle);
        let listed = report.listed.contains(&job.handle);
        // A job it lists without its run, as one it passed over, confirms
        // none of its links.
        let reported_spaces = match reported {
            Some(reported) => reported.job.space_ids.clone(),
            None if listed => Vec::new(),
            None => continue,
        };
        let newer = |links: &RunLinks| links.polled_after < report.polled_after;
        if !job.links.get(sender).is_none_or(newer) {
            continue;
        }
        let mut links = job.links.clone();
        // An entry without spaces stays, so an older report links the run
        // no more.
        let reported = RunLinks {
            polled_after: report.polled_after,
            spaces: reported_spaces,
        };
        links.insert(sender.clone(), reported);
        let spaces = Some(run_spaces(&links)).filter(|spaces| *spaces != run_spaces(&job.links));
        linked.push(Linked {
            space: job.space.clone(),
            links,
            spaces,
        });
    }
    linked
}

/// The spaces any machine of `links` links a run to, each once.
pub(crate) fn run_spaces(links: &BTreeMap<MemberId, RunLinks>) -> Vec<SpaceId> {
    let mut spaces: Vec<SpaceId> = Vec::new();
    for space in links.values().flat_map(|links| &links.spaces) {
        if !spaces.contains(space) {
            spaces.push(space.clone());
        }
    }
    spaces
}

/// Add to `merge` what becomes of each job `sender`'s `report` says it
/// queued itself. One it admitted runs there already, so it replaces a row
/// no machine claims but is never dropped.
fn merge_own_copies(
    merge: &mut Merge,
    (sender, report): (&MemberId, &JobReport),
    kept: &[Kept],
    gone: &HashSet<String>,
) {
    for reported in &report.jobs {
        let Some(local) = reported.local.as_ref() else {
            continue;
        };
        let handle = &reported.job.job.handle;
        let pooled = kept.iter().find(|job| &job.handle == handle);
        match own_copy(sender, &local.space, pooled, gone.contains(handle)) {
            OwnCopy::Stays => {}
            OwnCopy::Replaces(space) => {
                merge.replaced.push(space);
                merge.added.push(handle.clone());
            }
            OwnCopy::Dropped if local.admitted => {}
            OwnCopy::Dropped => merge.dropped.push(local.space.clone()),
        }
    }
}

/// What becomes of a job `sender` queued itself in `space`, which the pool
/// keeps as `kept` or, if `gone`, removed lately.
#[derive(Debug, PartialEq, Eq)]
enum OwnCopy {
    /// It stays `sender`'s claim: the pool adds the job, or grants it to
    /// `sender` there already.
    Stays,
    /// It replaces the pool's record of the job in this space, which no machine
    /// claims.
    Replaces(SpaceId),
    /// `sender` drops it, as another machine claims the job or another
    /// runner took it.
    Dropped,
}

fn own_copy(sender: &MemberId, space: &SpaceId, kept: Option<&Kept>, gone: bool) -> OwnCopy {
    match kept.map(|kept| (kept, &kept.claimer)) {
        None if gone => OwnCopy::Dropped,
        None => OwnCopy::Stays,
        Some((kept, None)) => OwnCopy::Replaces(kept.space.clone()),
        Some((kept, Some(claimer))) if claimer == sender && &kept.space == space => OwnCopy::Stays,
        Some(_) => OwnCopy::Dropped,
    }
}

/// A lower bound a stop set on a CI job, which the hub keeps for the job's
/// reruns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) run: ItemRef,
    pub(crate) name: String,
    pub(crate) bytes: u64,
}

/// The bounds of `bounds` each job `report` lists takes, by its handle: a
/// job of a stopped job's run and name is that job again, as its rerun.
/// A pooled job that `kept` names takes only a bound above its own, so a
/// report that lists it again changes nothing.
pub(crate) fn rerun_bounds<'a>(
    report: &'a JobReport,
    bounds: &'a [Bound],
    kept: impl Fn(&str) -> Option<u64>,
) -> Vec<(&'a str, u64)> {
    let mut bounded = Vec::new();
    for reported in &report.jobs {
        let job = &reported.job;
        let handle = job.job.handle.as_str();
        let of_job = |bound: &&Bound| bound.run == job.run.url && bound.name == job.job.name;
        let Some(bound) = bounds.iter().find(of_job) else {
            continue;
        };
        if kept(handle).is_none_or(|own| own < bound.bytes) {
            bounded.push((handle, bound.bytes));
        }
    }
    bounded
}

/// Whether a poll that asked for `polled` lists a waiting job that runs on
/// `labels`: the forge gives a runner the jobs whose labels it has, all of
/// them.
pub(crate) fn lists(polled: &[String], labels: &[String]) -> bool {
    labels.iter().all(|label| polled.contains(label))
}

/// What a machine has heard of the pool's revisions once it hears
/// `revision` in a reply as the member `machine`: the latest it heard as
/// that member. A revision it heard as another member, as before it joined
/// another hub or became one, is of another sequence, so it goes.
pub(crate) fn heard_as(
    earlier: Option<HeardRevision>,
    machine: &MemberId,
    revision: Revision,
) -> HeardRevision {
    let earlier = earlier.filter(|heard| &heard.machine == machine);
    HeardRevision {
        machine: machine.clone(),
        revision: earlier.map_or(revision, |heard| heard.revision.max(revision)),
    }
}

/// The pool's revision a report of the member `machine` polled after,
/// from what its machine had `heard` before the poll: none it heard as
/// another member.
pub(crate) fn revision_heard_as(
    heard: Option<HeardRevision>,
    machine: &MemberId,
) -> Option<Revision> {
    (heard.filter(|heard| &heard.machine == machine)).map(|heard| heard.revision)
}

/// Whether `report`'s poll began after the pool's revision `revision`, as
/// its machine had heard of a later one by then.
fn polled_after(report: &JobReport, revision: Revision) -> bool {
    report.polled_after.is_some_and(|after| after > revision)
}

/// Whether the pool still remembers a job it removed at `removed_at`, at
/// `now`.
pub(crate) fn remembered(removed_at: UnixTime, now: UnixTime) -> bool {
    now.duration_since(removed_at) < REMEMBERED
}

#[cfg(test)]
mod tests;
