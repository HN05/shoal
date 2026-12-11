//! The CI jobs in the hub's pool: each machine reports the jobs its
//! repositories' forges list as waiting, the hub keeps one record per job
//! with its space and number, and a machine gives back a job it claimed
//! and cannot start, as `docs/design/runner.md#the-hub-pools-the-jobs`
//! says.
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        numbering::Revision,
        pool::{
            HeardRevision, JobKey, JobLowerBound, JobReport, MergedJobs, PoolEntry, PooledTask,
            PooledWork, ReportedJob,
        },
    },
    space_names::{SpaceName, SpaceSelector},
};
use shoal_store::{State, Write};

use crate::{Hub, daemon::Daemon, time::UnixTime};

pub(crate) mod bounds;
mod decide;
pub(crate) mod labels;
pub(crate) mod records;

use records::{PooledJob, RunLinks};

impl Hub {
    /// Report `report`, one poll of a repository's waiting jobs, which
    /// began once this machine had `heard` of the pool's revision, to the
    /// hub's pool. Returns the spaces of the jobs this machine queued
    /// itself that it drops, as another machine claims each; none on a
    /// machine in no hub. Every other job it queued stays its claim until
    /// its runner launches, which it gives back as any job it claimed.
    /// Fails while the hub cannot be asked.
    pub async fn report_jobs(
        &self,
        daemon: &dyn Daemon,
        mut report: JobReport,
        heard: Option<HeardRevision>,
    ) -> Result<Option<Vec<SpaceId>>> {
        let Some(machine) = self.this_machine(daemon).await? else {
            return Ok(None);
        };
        // Held until the claims are kept, so no grant this machine records
        // meanwhile is missing from the report.
        let _turn = self.pool_turn.lock().await;
        report.claimed = self.claimed_spaces().await?;
        report.polled_after = decide::revision_heard_as(heard, &machine.id);
        let own: Vec<SpaceId> = (report.jobs.iter())
            .filter_map(|reported| reported.local.as_ref())
            .map(|local| local.space.clone())
            .collect();
        let merged = self.send_job_report(daemon, &machine.id, report).await?;
        self.hear_pool_revision(&machine.id, merged.merged_in);
        let dropped = merged.dropped;
        let kept = own.into_iter().filter(|space| !dropped.contains(space));
        self.keep_queued_claims(kept.collect()).await?;
        Ok(Some(dropped))
    }

    /// The pool's latest revision this machine heard in a reply to its job
    /// reports, none before the first.
    pub fn pool_revision_heard(&self) -> Option<HeardRevision> {
        self.heard_revision().clone()
    }

    /// Keep `revision`, of a reply this machine heard as `machine`.
    fn hear_pool_revision(&self, machine: &MemberId, revision: Revision) {
        let mut heard = self.heard_revision();
        *heard = Some(decide::heard_as(heard.take(), machine, revision));
    }

    fn heard_revision(&self) -> std::sync::MutexGuard<'_, Option<HeardRevision>> {
        (self.pool_revision_heard.lock()).unwrap_or_else(|poison| poison.into_inner())
    }

    /// Send `report` to the hub as the member `machine`, or merge it here
    /// on the hub, returning what the pool made of it. Its revision is of
    /// the hub `machine` belongs to, so it goes to no other: it fails once
    /// this machine left that hub, joined another or became one.
    async fn send_job_report(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        report: JobReport,
    ) -> Result<MergedJobs> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            anyhow::ensure!(
                &own == machine,
                "this machine became the hub as it reported"
            );
            return self.record_job_report(&own, report).await;
        }
        let call = Call::ReportJobs {
            report: Box::new(report),
        };
        match self.through_hub_as(machine, call).await? {
            Reply::JobsMerged(merged) => Ok(merged),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Record this machine's claims of the jobs of `spaces`, which it
    /// queued itself and the pool granted it.
    async fn keep_queued_claims(&self, spaces: Vec<SpaceId>) -> Result<()> {
        (self.store)
            .write(move |tx| {
                for space in &spaces {
                    super::claims::keep_queued(tx, space);
                }
                Ok(())
            })
            .await
    }

    /// Give back to the hub's pool the CI job of `space`, which this
    /// machine claimed and cannot start. It waits there again with its
    /// space and number.
    pub(super) async fn unclaim_job(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_unclaim(&own, space).await;
        }
        let call = Call::Unclaim {
            space: space.clone(),
        };
        super::delivered(self.through_hub(call).await?)
    }

    /// Tell the hub's pool that protection stopped a run of the CI job
    /// `bound` names, which its rerun's estimate starts from on every
    /// machine. Nothing on a machine in no hub. Fails while the hub cannot
    /// be asked.
    pub async fn tell_job_stopped(&self, daemon: &dyn Daemon, bound: JobLowerBound) -> Result<()> {
        if self.is_hub(daemon) {
            return self.record_job_stopped(bound).await;
        }
        if self.this_machine(daemon).await?.is_none() {
            return Ok(());
        }
        super::delivered(self.through_hub(Call::JobStopped { bound }).await?)
    }

    /// As the hub: keep `bound`, which a machine set as protection stopped
    /// a run of its job, for the job's rerun to take.
    pub(crate) async fn record_job_stopped(&self, bound: JobLowerBound) -> Result<()> {
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| {
                bounds::keep(tx, &bound, now);
                Ok(())
            })
            .await
    }

    /// The task of the CI job that waits in the hub's pool in the space
    /// `space` selects; none for any other space.
    pub async fn pooled_job(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
    ) -> Result<Option<PooledTask>> {
        let pooled = self.pool_entries(daemon).await?;
        let selected =
            (pooled.into_iter()).find(|entry| space.selects(&entry.task.space, entry.task.number));
        Ok(selected
            .map(|entry| entry.task)
            .filter(|task| task.job().is_some()))
    }

    /// As the hub: merge `sender`'s `report` into the pool, keeping the
    /// labels its runner polled for.
    pub(crate) async fn record_job_report(
        &self,
        sender: &MemberId,
        report: JobReport,
    ) -> Result<MergedJobs> {
        if let Some(origin) = &report.repository.origin {
            (self.runner_labels).keep(sender, origin, report.labels.clone());
        }
        let sender = sender.clone();
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| merge_report(tx, &sender, &report, now))
            .await
    }

    /// As the hub: put the job of `space`, which `machine` claimed, back
    /// in the pool, ungranted. A job granted to another machine, or gone
    /// meanwhile, stays as it is.
    pub(crate) async fn record_unclaim(&self, machine: &MemberId, space: &SpaceId) -> Result<()> {
        let (machine, space) = (machine.clone(), space.clone());
        (self.store)
            .write(move |tx| unclaim(tx, &machine, &space))
            .await
    }
}

/// Merge `sender`'s `report` into the pool at `now`, in a revision of its
/// own: remove the jobs it leaves out, note the sighting of those it lists,
/// and add those the pool lacks.
fn merge_report(
    tx: &Write<'_>,
    sender: &MemberId,
    report: &JobReport,
    now: UnixTime,
) -> Result<MergedJobs> {
    let revision = crate::directory::next_revision(tx)?;
    let origin = (report.repository.origin.as_deref())
        .context("a repository whose jobs the pool keeps has an origin")?;
    let state = tx.state();
    let entries = super::records::entries(&state);
    let rows = forget_unreadable(tx, records::of_origin(&state, origin), &entries);
    let kept = kept_jobs(&rows, &entries);
    let gone = records::gone(tx, origin, now);
    let merge = decide::merge((sender, report), &kept, &gone);
    for space in &merge.removed {
        records::remove(tx, space, now);
    }
    for space in &merge.replaced {
        records::replace(tx, space);
    }
    record_sightings(tx, &rows, &merge, revision)?;
    // After the sightings, which write the records as this read them.
    for space in &merge.released {
        unclaim(tx, sender, space)?;
    }
    for handle in &merge.added {
        let reported = (report.jobs.iter())
            .find(|reported| &reported.job.job.handle == handle)
            .context("the report lists the job it adds")?;
        add(tx, sender, (report, reported), (now, revision))?;
    }
    // After the adds, so a rerun the report adds takes its bound.
    give_bounds(tx, origin, report, now)?;
    Ok(MergedJobs {
        dropped: merge.dropped,
        merged_in: revision,
    })
}

/// Give each job `report` lists the lower bound the hub keeps for it, as
/// [`decide::rerun_bounds`] finds them, where it waits ungranted. A
/// granted job takes it from a later report, once it waits again.
fn give_bounds(tx: &Write<'_>, origin: &str, report: &JobReport, now: UnixTime) -> Result<()> {
    let bounds = bounds::current(tx, now);
    let state = tx.state();
    let rows = records::of_origin(&state, origin);
    let space_of = |handle: &str| {
        let row = rows.iter().find(|row| row.key.handle == handle);
        row.map(|row| row.space.clone())
    };
    let kept = |handle: &str| {
        let entry = super::records::entry_of(&state, &space_of(handle)?)?;
        entry.task.job()?.lower_bound
    };
    for (handle, bytes) in decide::rerun_bounds(report, &bounds, kept) {
        let Some(space) = space_of(handle) else {
            continue;
        };
        super::records::change(tx, &space, |mut task| {
            if let PooledWork::CiJob { job } = &mut task.work {
                job.lower_bound = Some(bytes);
            }
            Some(task)
        })?;
    }
    Ok(())
}

/// The jobs of `rows` as the merge reads them, each with what `entries`, the
/// pool's tasks, hold of it; none whose task is not a CI job.
fn kept_jobs(rows: &[records::JobRow], entries: &[PoolEntry]) -> Vec<decide::Kept> {
    (rows.iter())
        .filter_map(|row| {
            let entry = entries.iter().find(|entry| entry.task.space == row.space)?;
            Some(decide::Kept {
                space: row.space.clone(),
                handle: row.key.handle.clone(),
                labels: entry.task.job()?.job.labels.clone(),
                seen_in: row.job.seen_in,
                claimer: entry.grant.as_ref().map(|grant| grant.machine.clone()),
                recorded_in: row.job.recorded_in,
                links: row.job.links.clone(),
            })
        })
        .collect()
}

/// The jobs of `rows` whose pooled task `entries` holds, after taking out of
/// the pool those whose task another release wrote, which reads leave out:
/// the next report adds such a job again, in place of keeping a row that
/// would refuse it.
fn forget_unreadable(
    tx: &Write<'_>,
    rows: Vec<records::JobRow>,
    entries: &[PoolEntry],
) -> Vec<records::JobRow> {
    let (readable, unreadable): (Vec<_>, Vec<_>) = (rows.into_iter())
        .partition(|row| entries.iter().any(|entry| entry.task.space == row.space));
    for row in unreadable {
        records::replace(tx, &row.space);
    }
    readable
}

/// Record what `merge`, of the pool's revision `revision`, saw of the kept
/// jobs of `rows`: which revision last listed each, and the spaces each
/// machine links its run to, writing each job's record once.
fn record_sightings(
    tx: &Write<'_>,
    rows: &[records::JobRow],
    merge: &decide::Merge,
    revision: Revision,
) -> Result<()> {
    for row in rows {
        let seen = merge.seen.contains(&row.space);
        let linked = (merge.linked.iter()).find(|linked| linked.space == row.space);
        if !seen && linked.is_none() {
            continue;
        }
        let mut job = row.job.clone();
        if seen {
            job.seen_in = revision;
        }
        if let Some(linked) = linked {
            job.links = linked.links.clone();
            if let Some(spaces) = &linked.spaces {
                link_run_spaces(tx, &row.space, spaces.clone())?;
            }
        }
        records::set(tx, &row.space, job);
    }
    Ok(())
}

/// Drop the run links `member`'s reports gave the pooled jobs, as it left
/// the hub or was revoked: its later reports come as another member, which
/// unlink nothing of it. A job that waits ungranted takes its links from
/// then on.
pub(super) fn forget_links(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    for row in records::all(&tx.state()) {
        if !row.job.links.contains_key(member) {
            continue;
        }
        let mut job = row.job;
        job.links.remove(member);
        link_run_spaces(tx, &row.space, decide::run_spaces(&job.links))?;
        records::set(tx, &row.space, job);
    }
    Ok(())
}

/// Link the job of `space`, while it waits ungranted, to `spaces`, the
/// spaces its run is for. A granted job waits in its claimer's queue, which
/// reaches it there.
fn link_run_spaces(tx: &Write<'_>, space: &SpaceId, spaces: Vec<SpaceId>) -> Result<()> {
    super::records::change(tx, space, |mut task| {
        if let PooledWork::CiJob { job } = &mut task.work {
            job.space_ids = spaces;
        }
        Some(task)
    })?;
    Ok(())
}

/// Add `reported`, which `sender`'s `report` lists, to the pool at `now`,
/// in the pool's revision `revision`, in the space `sender` queued it in, if
/// any, else in a new one. A job
/// `sender` queued itself stays its claim, so no other machine claims it
/// while it waits there.
fn add(
    tx: &Write<'_>,
    sender: &MemberId,
    (report, reported): (&JobReport, &ReportedJob),
    (now, revision): (UnixTime, Revision),
) -> Result<()> {
    let origin = (report.repository.origin.clone())
        .context("a repository whose jobs the pool keeps has an origin")?;
    let job = &reported.job;
    let (space, number) = match &reported.local {
        Some(local) => (local.space.clone(), local.number),
        None => (SpaceId::generate(), SpaceNumber::default()),
    };
    let number = crate::directory::take_number_for_pool(tx, sender, &space, number)?;
    let task = PooledTask {
        space,
        number,
        name: SpaceName::derive(&job.job.name, "ci"),
        parent: Some(SpaceId::system()),
        repository: Some(report.repository.clone()),
        issues: Vec::new(),
        request: crate::placement::job_request(origin.clone(), sender.clone()),
        priority: None,
        queued_at: now,
        work: PooledWork::CiJob {
            job: Box::new(job.clone()),
        },
        assignees: Vec::new(),
    };
    super::records::keep_job(tx, &task, now)?;
    let key = JobKey {
        origin,
        handle: job.job.handle.clone(),
    };
    let own = reported.local.is_some();
    let links = RunLinks {
        polled_after: report.polled_after,
        spaces: job.space_ids.clone(),
    };
    let pooled = PooledJob {
        seen_in: revision,
        recorded_in: own.then_some(revision),
        links: BTreeMap::from([(sender.clone(), links)]),
    };
    records::add(tx, &task.space, &key, pooled);
    if own {
        super::records::claim(tx, &task.space, sender, now)?;
    }
    Ok(())
}

/// Put the job of `space`, granted to `machine`, back in the pool,
/// ungranted, keeping the number the pool holds for it.
pub(super) fn unclaim(tx: &Write<'_>, machine: &MemberId, space: &SpaceId) -> Result<()> {
    let Some(row) = records::of_space(&tx.state(), space) else {
        return Ok(());
    };
    if !super::records::ungrant(tx, space, machine) {
        return Ok(());
    }
    // Links a report changed while the job was granted reach its task now.
    link_run_spaces(tx, space, decide::run_spaces(&row.job.links))?;
    let waiting = PooledJob {
        recorded_in: None,
        ..row.job
    };
    records::set(tx, space, waiting);
    crate::directory::release_space_claim(tx, machine, space)
}

/// As the hub: settle `machine`'s claim of the job of `row`, granted to
/// it: it `recorded` the job's space, which keeps the pool's record while the
/// forge lists the job, or it refused the job, which waits again.
pub(super) fn confirm(
    tx: &Write<'_>,
    row: records::JobRow,
    machine: &MemberId,
    recorded: bool,
) -> Result<()> {
    if !recorded {
        return unclaim(tx, machine, &row.space);
    }
    let entry = (super::records::entry_of(&tx.state(), &row.space))
        .ok_or_else(|| anyhow!("the pool has the job of space {}", row.space))?;
    if entry.grant.is_none_or(|grant| &grant.machine != machine) {
        return Ok(());
    }
    let recorded = PooledJob {
        recorded_in: Some(crate::directory::next_revision(tx)?),
        ..row.job
    };
    records::set(tx, &row.space, recorded);
    crate::directory::keep_number_for_claim(tx, machine, &row.space, entry.task.number)
}

/// The entries of `entries` that wait for a machine: a job whose claimer
/// recorded it is that machine's from then on.
pub(super) fn unsettled(state: &State, entries: Vec<PoolEntry>) -> Vec<PoolEntry> {
    let recorded: std::collections::HashSet<SpaceId> = (records::all(state).into_iter())
        .filter(|row| row.job.recorded_in.is_some())
        .map(|row| row.space)
        .collect();
    (entries.into_iter())
        .filter(|entry| !recorded.contains(&entry.task.space))
        .collect()
}

#[cfg(test)]
mod tests;
