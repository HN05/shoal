use serde_json::json;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::events::{EventDetails, SpaceEvent};
use shoal_protocol::model::QueuedJob;

use super::*;
use crate::jobs::claimed::records::{self, Claim};
use crate::stand_in::Fixture;
use crate::time::UnixTime;

/// Claim a job whose runner the execution `execution` runs, at `peak`.
async fn claim(fixture: &Fixture, execution: &str, peak: i64) -> (QueueEntryId, SpaceId) {
    let workspace = fixture.record_workspace(execution).await;
    let job: QueuedJob = serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/31576", "workflow": "ci.yml",
            "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let id = QueueEntryId::from(format!("job-{execution}"));
    let claimed = crate::jobs::ClaimedJob {
        id: id.clone(),
        repository_id: fixture.repository().clone(),
        workspace_id: workspace.clone(),
        execution_id: Some(execution.into()),
        launched_at: None,
        job,
        runner_id: None,
        taken: false,
    };
    let mut claim = Claim::new(claimed, UnixTime::from_seconds(0));
    claim.peak_memory = Some(u64::try_from(peak).unwrap());
    (fixture.runner.store)
        .write(move |tx| records::add(tx, &claim))
        .await
        .unwrap();
    (id, workspace)
}

/// The peak memory recorded for the claimed job `id`.
async fn peak(fixture: &Fixture, id: &QueueEntryId) -> i64 {
    let id = id.clone();
    (fixture.runner.store)
        .read(move |db| {
            let claim = records::get(db, &id)?.unwrap();
            Ok(i64::try_from(claim.peak_memory.unwrap())?)
        })
        .await
        .unwrap()
}

/// The reasons of the job ends logged in `workspace`.
async fn ends(fixture: &Fixture, workspace: &SpaceId) -> Vec<String> {
    let workspace = workspace.clone();
    (fixture.runner.store)
        .write(move |db| {
            let mut query = db.prepare(
                "SELECT record FROM space_events WHERE space_id=?1 AND kind='job_ended'",
            )?;
            let records = query.query_map([workspace], |row| row.get::<_, String>(0))?;
            let mut reasons = Vec::new();
            for record in records {
                let details: EventDetails = serde_json::from_str(&record?)?;
                if let SpaceEvent::JobEnded { job } = details.event {
                    reasons.push(job.reason);
                }
            }
            Ok(reasons)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_jobs_scope_raises_its_peak_and_names_its_kills_in_its_end() {
    let fixture = Fixture::new("").await;
    let (calm, calm_space) = claim(&fixture, "calm", 3 << 30).await;
    let (killed, killed_space) = claim(&fixture, "killed", 1 << 30).await;
    let runner = &fixture.runner;

    let below = ScopeMemory {
        oom_kills: 0,
        peak: 2 << 30,
    };
    runner
        .record_job_memory(&"calm".into(), below)
        .await
        .unwrap();
    assert_eq!(peak(&fixture, &calm).await, 3 << 30);
    assert!(ends(&fixture, &calm_space).await.is_empty());

    let killed_memory = ScopeMemory {
        oom_kills: 2,
        peak: 5 << 30,
    };
    runner
        .record_job_memory(&"killed".into(), killed_memory)
        .await
        .unwrap();
    assert_eq!(peak(&fixture, &killed).await, 5 << 30);
    let ends = ends(&fixture, &killed_space).await;
    assert_eq!(ends.len(), 1);
    assert!(ends[0].contains("killed 2"), "{ends:?}");

    // An execution that ran no job records nothing.
    runner
        .record_job_memory(&"agent".into(), killed_memory)
        .await
        .unwrap();
}
