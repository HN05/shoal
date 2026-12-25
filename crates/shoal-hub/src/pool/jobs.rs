use shoal_protocol::repository::OriginKey;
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

    pub fn pool_revision_heard(&self) -> Option<HeardRevision> {
        self.heard_revision().clone()
    }

    fn hear_pool_revision(&self, machine: &MemberId, revision: Revision) {
        let mut heard = self.heard_revision();
        *heard = Some(decide::heard_as(heard.take(), machine, revision));
    }

    fn heard_revision(&self) -> std::sync::MutexGuard<'_, Option<HeardRevision>> {
        (self.pool_revision_heard.lock()).unwrap_or_else(|poison| poison.into_inner())
    }

    /// The report's revision is of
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

    pub async fn tell_job_stopped(&self, daemon: &dyn Daemon, bound: JobLowerBound) -> Result<()> {
        if self.is_hub(daemon) {
            return self.record_job_stopped(bound).await;
        }
        if self.this_machine(daemon).await?.is_none() {
            return Ok(());
        }
        super::delivered(self.through_hub(Call::JobStopped { bound }).await?)
    }

    pub(crate) async fn record_job_stopped(&self, bound: JobLowerBound) -> Result<()> {
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| {
                bounds::keep(tx, &bound, now);
                Ok(())
            })
            .await
    }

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

    pub(crate) async fn record_unclaim(&self, machine: &MemberId, space: &SpaceId) -> Result<()> {
        self.withdraw_bid(machine, space).await;
        let (machine, space) = (machine.clone(), space.clone());
        (self.store)
            .write(move |tx| unclaim(tx, &machine, &space))
            .await
    }
}

fn merge_report(
    tx: &Write<'_>,
    sender: &MemberId,
    report: &JobReport,
    now: UnixTime,
) -> Result<MergedJobs> {
    let revision = crate::directory::next_revision(tx)?;
    let origin = (report.repository.origin.as_ref())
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

fn give_bounds(
    tx: &Write<'_>,
    origin: &OriginKey,
    report: &JobReport,
    now: UnixTime,
) -> Result<()> {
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
            Ok(Some(task))
        })?;
    }
    Ok(())
}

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

/// The next report adds such a job again, in place of keeping a row that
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

/// The member's later reports come as another member, which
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

fn link_run_spaces(tx: &Write<'_>, space: &SpaceId, spaces: Vec<SpaceId>) -> Result<()> {
    super::records::change(tx, space, |mut task| {
        if let PooledWork::CiJob { job } = &mut task.work {
            job.space_ids = spaces;
        }
        Ok(Some(task))
    })?;
    Ok(())
}

/// A job `sender` queued itself stays its claim, so no other machine claims it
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
        parent: SpaceId::system(),
        repository: Some(report.repository.clone()),
        issues: Vec::new(),
        planning: None,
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
        super::records::claim_at(tx, &task.space, sender, task.blocker_revision(), now)?;
    }
    Ok(())
}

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
