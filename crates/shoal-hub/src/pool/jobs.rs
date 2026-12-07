//! The CI jobs in the hub's pool: each machine reports the jobs its
//! repositories' forges list as waiting, the hub keeps one row per job
//! with its space and number, and a machine gives back a job it claimed
//! and cannot start, as `docs/design/runner.md#the-hub-pools-the-jobs`
//! says.
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow};
use shoal_ids::{
    member_ids::MemberId,
    queue_entry_ids::QueueEntryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        pool::{JobKey, JobReport, PoolEntry, PooledTask, PooledWork, ReportedJob},
    },
    space_names::SpaceName,
};
use shoal_store::Write;

use crate::{Hub, daemon::Daemon, time::UnixTime};

mod decide;
pub(crate) mod records;

use records::PooledJob;

impl Hub {
    /// Report `report`, one poll of a repository's waiting jobs, to the
    /// hub's pool. Returns the spaces of the jobs this machine queued
    /// itself that it drops, as another machine claims each; none on a
    /// machine in no hub. Every other job it queued stays its claim until
    /// its runner launches, which it gives back as any job it claimed.
    /// Fails while the hub cannot be asked.
    pub async fn report_jobs(
        &self,
        daemon: &dyn Daemon,
        mut report: JobReport,
    ) -> Result<Option<Vec<SpaceId>>> {
        // Held until the claims are kept, so no grant this machine records
        // meanwhile is missing from the report.
        let _turn = self.pool_turn.lock().await;
        report.claimed = (self.store.read(super::claims::all).await?.into_iter())
            .map(|claimed| claimed.space)
            .collect();
        let own: Vec<SpaceId> = (report.jobs.iter())
            .filter_map(|reported| reported.local.as_ref())
            .map(|local| local.space.clone())
            .collect();
        let Some(dropped) = self.send_job_report(daemon, report).await? else {
            return Ok(None);
        };
        let kept = own.into_iter().filter(|space| !dropped.contains(space));
        self.keep_queued_claims(kept.collect()).await?;
        Ok(Some(dropped))
    }

    /// Send `report` to the hub, or merge it here on the hub. Returns the
    /// spaces of this machine's own jobs it drops; none in no hub.
    async fn send_job_report(
        &self,
        daemon: &dyn Daemon,
        report: JobReport,
    ) -> Result<Option<Vec<SpaceId>>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_job_report(&own, report).await.map(Some);
        }
        if self.this_machine(daemon).await?.is_none() {
            return Ok(None);
        }
        let call = Call::ReportJobs {
            report: Box::new(report),
        };
        match self.through_hub(call).await? {
            Reply::JobsMerged(dropped) => Ok(Some(dropped)),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Record this machine's claims of the jobs of `spaces`, which it
    /// queued itself and the pool granted it.
    async fn keep_queued_claims(&self, spaces: Vec<SpaceId>) -> Result<()> {
        (self.store)
            .write(move |tx| {
                for space in &spaces {
                    super::claims::keep_queued(tx, space)?;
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

    /// The task of the CI job of `space`, which waits in the hub's pool.
    pub async fn pooled_job(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<PooledTask> {
        let pooled = self.pool_entries(daemon).await?;
        let entry = (pooled.into_iter())
            .find(|entry| &entry.task.space == space)
            .with_context(|| format!("space {space} no longer waits in the hub's pool"))?;
        anyhow::ensure!(
            entry.task.job().is_some(),
            "space {space} waits in the hub's pool for a start, which a machine claims once its queue has room"
        );
        Ok(entry.task)
    }

    /// Claim the CI job of `space`, which waits in the hub's pool, for this
    /// machine now, as `shoal queue start` asks, and queue it here,
    /// returning its entry. The start overrides the limits but not what the
    /// runner runs: a job this machine's runner does not run is refused.
    pub async fn claim_pooled_job(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
    ) -> Result<QueueEntryId> {
        let _turn = self.pool_turn.lock().await;
        let pooled = self.pooled_job(daemon, space).await?;
        let runs = match (pooled.request.origin.as_deref(), pooled.job()) {
            (Some(origin), Some(job)) => daemon.pooled_jobs().runs_job(origin, job).await?,
            _ => false,
        };
        anyhow::ensure!(
            runs,
            "this machine's runner does not run the job of space {space}: it lacks the repository, its runner or the job's labels, or passed the job over"
        );
        let task = (self.claim_task(daemon, space).await?)
            .with_context(|| format!("another machine claimed space {space} meanwhile"))?;
        (self.record_granted_job(daemon, &task).await?)
            .with_context(|| format!("the job of space {space} stands here already"))
    }

    /// As the hub: merge `sender`'s `report` into the pool, returning the
    /// spaces of `sender`'s own jobs it drops.
    pub(crate) async fn record_job_report(
        &self,
        sender: &MemberId,
        mut report: JobReport,
    ) -> Result<Vec<SpaceId>> {
        let sender = sender.clone();
        let now = UnixTime::now();
        (report.polled_at, report.listed_at) = self.hub_poll_times(&sender, &report, now);
        (self.store)
            .write(move |tx| merge_report(tx, &sender, &report, now))
            .await
    }

    /// When `report`, which `sender` sent and the hub read at `now`, began
    /// and ended its read, by the hub's clock, so reports of machines whose
    /// clocks differ compare.
    fn hub_poll_times(
        &self,
        sender: &MemberId,
        report: &JobReport,
        now: UnixTime,
    ) -> (UnixTime, UnixTime) {
        let mut offsets = (self.clock_offsets.lock()).unwrap_or_else(|poison| poison.into_inner());
        let offset = decide::clock_offset(offsets.get(sender).copied(), report.sent_at, now);
        offsets.insert(sender.clone(), offset);
        let at = |time| decide::hub_poll_time(time, offset, now);
        (at(report.polled_at), at(report.listed_at))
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

/// Merge `sender`'s `report`, whose poll time is by the hub's clock, into
/// the pool at `now`: remove the jobs it leaves out, note the sighting of
/// those it lists, and add those the pool lacks. Returns the spaces of `sender`'s own jobs it drops.
fn merge_report(
    tx: &Write<'_>,
    sender: &MemberId,
    report: &JobReport,
    now: UnixTime,
) -> Result<Vec<SpaceId>> {
    let origin = (report.repository.origin.as_deref())
        .context("a repository whose jobs the pool keeps has an origin")?;
    let entries = super::records::entries(tx)?;
    let rows = forget_unreadable(tx, records::of_origin(tx, origin)?, &entries)?;
    let kept: Vec<decide::Kept> = (rows.iter())
        .filter_map(|row| {
            let entry = entries.iter().find(|entry| entry.task.space == row.space)?;
            Some(decide::Kept {
                space: row.space.clone(),
                handle: row.key.handle.clone(),
                labels: entry.task.job()?.job.labels.clone(),
                last_seen: row.job.last_seen,
                claimer: entry.grant.as_ref().map(|grant| grant.machine.clone()),
                recorded_at: row.job.recorded_at,
                links: row.job.links.clone(),
            })
        })
        .collect();
    let gone = records::gone(tx, origin, now)?;
    let merge = decide::merge((sender, report), &kept, &gone);
    for space in &merge.removed {
        records::remove(tx, space, now)?;
    }
    for space in &merge.replaced {
        records::replace(tx, space)?;
    }
    record_sightings(tx, &rows, &merge, report.listed_at)?;
    // After the sightings, which write the records as this read them.
    for space in &merge.released {
        unclaim(tx, sender, space)?;
    }
    for handle in &merge.added {
        let reported = (report.jobs.iter())
            .find(|reported| &reported.job.job.handle == handle)
            .context("the report lists the job it adds")?;
        add(tx, sender, (report, reported), now)?;
    }
    Ok(merge.dropped)
}

/// The jobs of `rows` whose pooled task `entries` holds, after taking out of
/// the pool those whose task another release wrote, which reads leave out:
/// the next report adds such a job again, in place of keeping a row that
/// would refuse it.
fn forget_unreadable(
    tx: &Write<'_>,
    rows: Vec<records::JobRow>,
    entries: &[PoolEntry],
) -> Result<Vec<records::JobRow>> {
    let (readable, unreadable): (Vec<_>, Vec<_>) = (rows.into_iter())
        .partition(|row| entries.iter().any(|entry| entry.task.space == row.space));
    for row in unreadable {
        records::replace(tx, &row.space)?;
    }
    Ok(readable)
}

/// Record what `merge` saw of the kept jobs of `rows` at `listed_at`: when
/// a report last listed each, and the spaces each machine links its run to,
/// writing each job's record once.
fn record_sightings(
    tx: &Write<'_>,
    rows: &[records::JobRow],
    merge: &decide::Merge,
    listed_at: UnixTime,
) -> Result<()> {
    for row in rows {
        let seen = merge.seen.contains(&row.space);
        let linked = (merge.linked.iter()).find(|linked| linked.space == row.space);
        if !seen && linked.is_none() {
            continue;
        }
        let mut job = row.job.clone();
        if seen {
            job.last_seen = listed_at;
        }
        if let Some(linked) = linked {
            job.links = linked.links.clone();
            link_run_spaces(tx, &row.space, linked.spaces.clone())?;
        }
        records::set(tx, &row.space, job)?;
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
/// in the space `sender` queued it in, if any, else in a new one. A job
/// `sender` queued itself stays its claim, so no other machine claims it
/// while it waits there.
fn add(
    tx: &Write<'_>,
    sender: &MemberId,
    (report, reported): (&JobReport, &ReportedJob),
    now: UnixTime,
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
    };
    super::records::keep_job(tx, &task, now)?;
    let key = JobKey {
        origin,
        handle: job.job.handle.clone(),
    };
    let own = reported.local.is_some();
    let links = match job.space_ids.is_empty() {
        true => BTreeMap::new(),
        false => BTreeMap::from([(sender.clone(), job.space_ids.clone())]),
    };
    let pooled = PooledJob {
        last_seen: report.listed_at,
        recorded_at: own.then_some(now),
        links,
    };
    records::add(tx, &task.space, &key, pooled)?;
    if own {
        super::records::claim(tx, &task.space, sender, now)?;
    }
    Ok(())
}

/// Put the job of `space`, granted to `machine`, back in the pool,
/// ungranted, keeping the number the pool holds for it.
fn unclaim(tx: &Write<'_>, machine: &MemberId, space: &SpaceId) -> Result<()> {
    let Some(row) = records::of_space(tx, space)? else {
        return Ok(());
    };
    if !super::records::ungrant(tx, space, machine)? {
        return Ok(());
    }
    // Links a report changed while the job was granted reach its task now.
    link_run_spaces(tx, space, decide::run_spaces(&row.job.links))?;
    let waiting = PooledJob {
        recorded_at: None,
        ..row.job
    };
    records::set(tx, space, waiting)?;
    crate::directory::release_space_claim(tx, machine, space)
}

/// As the hub: settle `machine`'s claim of the job of `row`, granted to
/// it: it `recorded` the job's space, which keeps the pool's row while the
/// forge lists the job, or it refused the job, which waits again.
pub(super) fn confirm(
    tx: &Write<'_>,
    row: records::JobRow,
    machine: &MemberId,
    recorded: bool,
    now: UnixTime,
) -> Result<()> {
    if !recorded {
        return unclaim(tx, machine, &row.space);
    }
    let entry = (super::records::entry_of(tx, &row.space)?)
        .ok_or_else(|| anyhow!("the pool has the job of space {}", row.space))?;
    if entry.grant.is_none_or(|grant| &grant.machine != machine) {
        return Ok(());
    }
    let recorded = PooledJob {
        recorded_at: Some(now),
        ..row.job
    };
    records::set(tx, &row.space, recorded)?;
    crate::directory::keep_number_for_claim(tx, machine, &row.space, entry.task.number)
}

/// The entries of `entries` that wait for a machine: a job whose claimer
/// recorded it is that machine's from then on.
pub(super) fn unsettled(
    tx: &rusqlite::Connection,
    entries: Vec<PoolEntry>,
) -> Result<Vec<PoolEntry>> {
    let recorded: std::collections::HashSet<SpaceId> = (records::all(tx)?.into_iter())
        .filter(|row| row.job.recorded_at.is_some())
        .map(|row| row.space)
        .collect();
    Ok((entries.into_iter())
        .filter(|entry| !recorded.contains(&entry.task.space))
        .collect())
}

#[cfg(test)]
mod tests;
