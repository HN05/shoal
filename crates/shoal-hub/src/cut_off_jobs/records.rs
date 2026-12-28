use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::forge::{items::reference::ItemRef, numbers::JobId};
use shoal_protocol::hub::reruns::{CutOffJob, JobSource};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::members::record::HubMemberKind;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) HeldJobKind(StoredJob) kind hub_ci_job_reruns {
        const REFERENCES: &'static [Reference<StoredJob>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |job| Some(Key::new(job.member_id.as_str())),
            OnRemove::Refuse,
        )];

        fn key(job: &StoredJob) -> Key {
            job_key(&job.run, job.job)
        }
    }
    schema = crate::SCHEMA;
    writer = HeldJobWriter;
    samples = tests::jobs();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredJob {
    run: ItemRef,
    job: JobId,
    member_id: MemberId,
    name: String,
    cut_off_by: String,
    stopped_at: UnixTime,
    handle: Option<String>,
    source: Option<JobSource>,
}

fn job_key(run: &ItemRef, job: JobId) -> Key {
    Key::of(&[run.url(), &job.to_string()])
}

#[derive(Debug)]
pub(super) struct Held {
    pub job: CutOffJob,
    pub member: MemberId,
}

pub(super) fn keep(tx: &Write<'_>, member: &MemberId, jobs: &[CutOffJob]) {
    for job in jobs {
        let stored = StoredJob {
            run: job.run.clone(),
            job: job.job,
            member_id: member.clone(),
            handle: job.handle.clone(),
            name: job.name.clone(),
            cut_off_by: job.cut_off_by.clone(),
            stopped_at: job.stopped_at,
            source: job.source.clone(),
        };
        tx.put(&HeldJobWriter::new(), stored);
    }
}

pub(super) fn held_jobs(state: &State) -> Vec<Held> {
    (state.all::<HeldJobKind>())
        .map(|stored| Held {
            job: CutOffJob {
                run: stored.run.clone(),
                job: stored.job,
                handle: stored.handle.clone(),
                name: stored.name.clone(),
                cut_off_by: stored.cut_off_by.clone(),
                stopped_at: stored.stopped_at,
                source: stored.source.clone(),
            },
            member: stored.member_id.clone(),
        })
        .collect()
}

pub(super) fn forget(tx: &Write<'_>, job: &CutOffJob) {
    let key = job_key(&job.run, job.job);
    let state = tx.state();
    let held = state.get::<HeldJobKind>(&key);
    if held.is_some_and(|held| held.handle == job.handle) {
        tx.remove(&HeldJobWriter::new(), &key);
    }
}

#[cfg(test)]
mod tests;
