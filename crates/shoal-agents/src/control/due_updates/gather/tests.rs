use std::time::Duration;

use shoal_forge_types::ci::runner::{JobRun, Trigger};
use shoal_forge_types::numbers::PullNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use std::path::Path;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::runs::CommandKey;
use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::{migrated_with, seeded, seeds, write_with};

use super::{KnownJob, RunnerJob, known_jobs, pr_runs, queued_command_ends};
use crate::control::due_updates::CiJob;
use crate::model::QueuedJob;
use crate::model::{EntryWait, HeldBy};
use crate::queue::state::{Measured, MeasuredKind, OneShotWork, Serving, WaitingOneShot};
use crate::state::QueueState;

const STARTED: UnixTime = UnixTime::from_seconds(10_000);

fn space() -> SpaceId {
    "space".into()
}

/// A job named `name` of run `run`, started by `trigger`, for `spaces`.
fn job(run: u64, name: &str, trigger: Trigger, spaces: Vec<SpaceId>) -> KnownJob {
    let job = QueuedJob {
        job: serde_json::from_value(serde_json::json!({
            "handle": name, "id": 1, "run": run, "name": name, "labels": ["shoal"],
        }))
        .unwrap(),
        run: JobRun {
            url: format!("https://forge.example/team/repo/actions/runs/{run}")
                .parse()
                .unwrap(),
            workflow: Some("ci.yml".into()),
            commit: "abc".into(),
            trigger,
            reference: None,
            fork: false,
        },
        space_ids: spaces,
        default_branch: false,
        lower_bound: None,
    };
    KnownJob {
        repository: "repo".into(),
        job,
        starts: Some(STARTED),
    }
}

fn pull() -> Trigger {
    Trigger::Pull {
        number: PullNumber::new(4),
    }
}

#[test]
fn the_jobs_of_each_pr_run_of_the_space_group_by_run() {
    let jobs = [
        job(1, "lint", pull(), vec![space()]),
        job(1, "test", pull(), vec![space()]),
        job(2, "lint", pull(), vec![space()]),
    ];
    let runs_for = |job: &KnownJob| (job.job.job.name == "test").then_some(Duration::from_secs(60));

    let runs = pr_runs(&space(), &jobs, runs_for);

    let mut sizes: Vec<usize> = runs.values().map(Vec::len).collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [1, 2], "{runs:?}");
    let first = runs.get(&jobs[0].job.run.url);
    let measured = CiJob {
        starts: Some(STARTED),
        runs_for: Some(Duration::from_secs(60)),
    };
    assert!(
        first.is_some_and(|jobs| jobs.contains(&measured)),
        "{runs:?}"
    );
}

#[test]
fn branch_runs_and_other_spaces_runs_are_left_out() {
    let jobs = [
        job(1, "lint", Trigger::Branch("main".into()), vec![space()]),
        job(2, "lint", pull(), vec!["other".into()]),
    ];

    let runs = pr_runs(&space(), &jobs, |_| None);

    assert!(runs.is_empty(), "{runs:?}");
}

const NOW: UnixTime = UnixTime::from_seconds(20_000);

/// A `shoal run` command of `space` that waits to start, or, with
/// `resume`, a paused one that waits to resume.
fn waiting_command(id: &str, space: &str, resume: bool) -> WaitingOneShot {
    WaitingOneShot {
        id: id.into(),
        repository: "repo".into(),
        serving: Some(Serving {
            space: space.into(),
            queued_after: 0,
        }),
        work: OneShotWork::Measured(Measured {
            kind: MeasuredKind::Command(CommandKey::Named("test".into())),
            estimate: None,
            per_job: None,
            needs: Default::default(),
            exclusive: Vec::new(),
        }),
        weight: None,
        footprint: None,
        runs_for: Some(Duration::from_secs(120)),
        requested_at: NOW,
        after_stop: false,
        resume,
        profile: None,
    }
}

#[test]
fn only_the_spaces_queued_commands_predict_ends_and_a_resume_none() {
    let waiting = vec![
        waiting_command("start", "space", false),
        waiting_command("resume", "space", true),
        waiting_command("other", "other", false),
    ];

    let ends = queued_command_ends(&space(), waiting, |_| Some(EntryWait::Next), NOW);

    assert_eq!(ends, [Some(NOW + Duration::from_secs(120))]);
}

/// A job of the space whose runner handle is `handle`.
fn queued_job(handle: &str) -> QueuedJob {
    let mut known = job(1, handle, pull(), vec![space()]);
    known.job.job.handle = handle.into();
    known.job
}

/// The ID of the job entry whose handle is `handle`, waiting or admitted.
fn entry_of(state: &shoal_store::State, handle: &str) -> QueueEntryId {
    let entries = [QueueState::Queued, QueueState::Starting]
        .into_iter()
        .flat_map(|queue_state| crate::queue::jobs::in_state(state, queue_state, None));
    let mut entries = entries.filter(|entry| entry.job.job.handle == handle);
    entries
        .next()
        .map(|entry| entry.id)
        .unwrap_or_else(|| "missing".into())
}

#[test]
fn known_jobs_start_by_claim_admission_and_booking() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let repository = shoal_protocol::test_support::repository("repo", Path::new("/repo"));
    seeded(&mut db, |tx| seeds::repository(tx, &repository)).unwrap();
    let db = &write_with(&mut db, crate::migrations::TESTED).unwrap();
    seeds::bare_space(db, &space()).unwrap();
    for handle in ["claimed", "booked", "unbooked", "admitted"] {
        crate::queue::jobs::queue(
            db,
            &"repo".into(),
            (&queued_job(handle), UnixTime::now()),
            &space(),
        );
    }
    let admitted = entry_of(&db.state(), "admitted");
    let moved =
        crate::queue::store::transition(db, &admitted, &[EntryState::Queued], EntryState::Starting);
    assert_eq!(moved, shoal_store::transitions::Transition::Moved);
    let state = db.state();
    let launched_at = NOW - Duration::from_secs(60);
    let claimed = vec![
        RunnerJob {
            entry: entry_of(&state, "claimed"),
            repository: "repo".into(),
            job: queued_job("claimed"),
            started: None,
        },
        RunnerJob {
            entry: "launched".into(),
            repository: "repo".into(),
            job: queued_job("launched"),
            started: Some(launched_at),
        },
    ];
    let booked_entry = entry_of(&state, "booked");
    let booked_at = NOW + Duration::from_secs(120);
    let wait_of = |id: &QueueEntryId| {
        (*id == booked_entry).then_some(EntryWait::Held {
            held_by: HeldBy::Booked {
                needed: 1,
                left: 0,
                at: Some(booked_at),
                whole_machine: false,
            },
            machine: None,
        })
    };

    let known = known_jobs(&state, claimed, wait_of, NOW);

    let mut starts: Vec<(String, Option<UnixTime>)> = (known.iter())
        .map(|job| (job.job.job.handle.clone(), job.starts))
        .collect();
    starts.sort();
    let expected = [
        ("admitted", Some(NOW)),
        ("booked", Some(booked_at)),
        ("claimed", Some(NOW)),
        ("launched", Some(launched_at)),
        ("unbooked", None),
    ]
    .map(|(handle, starts)| (handle.to_owned(), starts));
    assert_eq!(starts, expected);
}
