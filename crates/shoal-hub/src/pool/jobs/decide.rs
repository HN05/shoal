//! The hub's decisions over the CI jobs in its pool: how a machine's report
//! of a forge's waiting jobs changes what the pool keeps, and how long it
//! remembers a job it removed. Pure functions over what the report's
//! transaction read.
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::JobReport;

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
    /// The poll time of the latest report that listed it.
    pub(crate) last_seen: UnixTime,
    /// The machine it is granted to, if any.
    pub(crate) claimer: Option<MemberId>,
    /// When the hub recorded that its claimer holds it.
    pub(crate) recorded_at: Option<UnixTime>,
    /// The spaces each machine's latest report links its run to.
    pub(crate) links: BTreeMap<MemberId, Vec<SpaceId>>,
}

/// A kept job's run links from a report on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Linked {
    pub(crate) space: SpaceId,
    /// The spaces each machine links the run to.
    pub(crate) links: BTreeMap<MemberId, Vec<SpaceId>>,
    /// Their union, the spaces the run is for, through which a scope on any
    /// machine reaches the job.
    pub(crate) spaces: Vec<SpaceId>,
}

/// How long after what it would undo a report must have polled, to remove
/// a job last sighted then or release a grant recorded then: longer than a
/// report takes to arrive, which a machine's first report since the hub
/// started counts into its clock's offset and so dates later than its poll.
pub(crate) const REPORT_MARGIN: Duration = Duration::from_secs(30);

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
    /// The kept jobs it would list but leaves out, though it polled after a
    /// report last listed them: another runner took each, or its run was
    /// cancelled.
    pub(crate) removed: Vec<SpaceId>,
    /// The kept jobs the reporting machine recorded as its own before it
    /// polled and the forge lists still, which it holds neither as a job nor
    /// as a claim: the claim went with a reply that never came, or a start
    /// that failed, so each waits in the pool again.
    pub(crate) released: Vec<SpaceId>,
    /// The spaces of the jobs the reporting machine queued itself that it
    /// drops, as another machine claims each, or the pool removed it
    /// lately. Every other job it queued itself stays its claim, in its
    /// space, so no other machine claims one that waits in its queue.
    pub(crate) dropped: Vec<SpaceId>,
}

/// What `sender`'s `report` changes in the pool, which keeps `kept` of its
/// repository and removed the jobs of `gone`'s handles lately. A report
/// polled before a job's last sighting is older news than that sighting,
/// so it removes nothing it leaves out. A report whose poll asked for other
/// labels than a job's could not list it, so it removes it neither.
pub(crate) fn merge(
    (sender, report): (&MemberId, &JobReport),
    kept: &[Kept],
    gone: &HashSet<String>,
) -> Merge {
    let listed: HashSet<&str> = report.listed.iter().map(String::as_str).collect();
    let mut merge = Merge::default();
    for job in kept {
        if listed.contains(job.handle.as_str()) {
            if report.listed_at > job.last_seen {
                merge.seen.push(job.space.clone());
            }
        } else if report.polled_at > job.last_seen + REPORT_MARGIN
            && lists(&report.labels, &job.labels)
        {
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

/// The kept jobs of `kept` that `sender` recorded as its own and `report`
/// lists among `listed`, but holds neither as a job nor as a claim. A grant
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
        .filter(|job| (job.recorded_at).is_some_and(|at| at + REPORT_MARGIN < report.polled_at))
        .filter(|job| listed.contains(job.handle.as_str()) && !held.contains(&job.space))
        .map(|job| job.space.clone())
        .collect()
}

/// The kept jobs whose run `sender`'s `report` links to other spaces than
/// `kept` holds for `sender`, each with `sender`'s links replaced by the
/// report's, so a space that no longer links the run reaches the job no more.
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
        let mut links = job.links.clone();
        match reported_spaces.is_empty() {
            true => links.remove(sender),
            false => links.insert(sender.clone(), reported_spaces),
        };
        if links != job.links {
            let spaces = run_spaces(&links);
            linked.push(Linked {
                space: job.space.clone(),
                links,
                spaces,
            });
        }
    }
    linked
}

/// The spaces any machine of `links` links a run to, each once.
pub(crate) fn run_spaces(links: &BTreeMap<MemberId, Vec<SpaceId>>) -> Vec<SpaceId> {
    let mut spaces: Vec<SpaceId> = Vec::new();
    for space in links.values().flatten() {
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
    /// It replaces the pool's row of the job in this space, which no machine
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

/// Whether a poll that asked for `polled` lists a waiting job that runs on
/// `labels`: the forge gives a runner the jobs whose labels it has, all of
/// them.
pub(crate) fn lists(polled: &[String], labels: &[String]) -> bool {
    labels.iter().all(|label| polled.contains(label))
}

/// How far, in seconds, a machine's clock runs behind the hub's, from
/// `earlier`, the least gap its reports showed, and a report it sent at
/// `sent_at` by its clock that the hub read at `now`. A report's gap holds
/// its delivery too, which only lengthens it, so the least gap comes nearest
/// to the clocks' own.
pub(crate) fn clock_offset(earlier: Option<i64>, sent_at: UnixTime, now: UnixTime) -> i64 {
    let gap = now.seconds() - sent_at.seconds();
    earlier.map_or(gap, |earlier| earlier.min(gap))
}

/// The time a report polled at `polled_at` by its machine's clock, which
/// runs `offset` seconds behind the hub's, by the hub's clock, never later
/// than `now`, so reports of machines whose clocks differ compare.
pub(crate) fn hub_poll_time(polled_at: UnixTime, offset: i64, now: UnixTime) -> UnixTime {
    UnixTime::from_seconds((polled_at.seconds() + offset).min(now.seconds()))
}

/// Whether the pool still remembers a job it removed at `removed_at`, at
/// `now`.
pub(crate) fn remembered(removed_at: UnixTime, now: UnixTime) -> bool {
    now.duration_since(removed_at) < REMEMBERED
}

#[cfg(test)]
mod tests;
