use std::path::Path;

use serde_json::json;
use shoal_store::test_support::{migrated_with, seeded, seeds};

use super::*;

/// A database with the repositories `a` and `b`.
fn database() -> Connection {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    for id in ["a", "b"] {
        let repository = shoal_protocol::test_support::repository(id, &Path::new("/").join(id));
        seeded(&mut db, |tx| seeds::repository(tx, &repository)).unwrap();
    }
    db
}

fn job(handle: &str) -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": handle, "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap()
}

/// Queue a job for each of `handles`, each in a space named after it.
fn queue_jobs(db: &shoal_store::Write<'_>, repository: &str, handles: &[&str]) {
    for handle in handles {
        let space = SpaceId::from(*handle);
        seeds::bare_space(db, &space).unwrap();
        queue(db, &repository.into(), &job(handle), &space).unwrap();
    }
}

fn sorted(spaces: Vec<SpaceId>) -> Vec<String> {
    let mut spaces: Vec<String> = spaces.into_iter().map(String::from).collect();
    spaces.sort();
    spaces
}

/// Admit the job entry of `handle`, as the queue does once it starts.
fn admit(db: &shoal_store::Write<'_>, handle: &str) {
    let waiting = in_state(db, QueueState::Queued, None).unwrap();
    let entry = (waiting.iter()).find(|entry| entry.job.job.handle == handle);
    let id = &entry.unwrap().id;
    let moved = crate::queue::store::QueueLifecycle::transition(
        db,
        id,
        &[QueueState::Queued],
        QueueState::Starting,
    );
    assert_eq!(moved.unwrap(), shoal_store::transitions::Transition::Moved);
}

fn handles(entries: &[JobEntry]) -> Vec<&str> {
    let handles = entries.iter().map(|entry| entry.job.job.handle.as_str());
    handles.collect()
}

#[test]
fn the_jobs_in_a_state_are_read_in_queue_order_of_one_or_every_repository() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    queue_jobs(db, "a", &["a1", "a2"]);
    queue_jobs(db, "b", &["b1"]);
    admit(db, "a1");

    let waiting = in_state(db, QueueState::Queued, None).unwrap();
    assert_eq!(handles(&waiting), ["a2", "b1"]);
    let of_a = in_state(db, QueueState::Queued, Some(&"a".into())).unwrap();
    assert_eq!(handles(&of_a), ["a2"]);
    assert_eq!(of_a[0].repository, "a");
    let admitted = in_state(db, QueueState::Starting, None).unwrap();
    assert_eq!(handles(&admitted), ["a1"]);
}

#[test]
fn an_entry_removed_by_its_id_leaves_the_others() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    queue_jobs(db, "a", &["a1", "a2"]);
    admit(db, "a1");
    let admitted = in_state(db, QueueState::Starting, None).unwrap();

    remove(db, &admitted[0].id).unwrap();
    assert!(in_state(db, QueueState::Starting, None).unwrap().is_empty());
    assert_eq!(
        handles(&in_state(db, QueueState::Queued, None).unwrap()),
        ["a2"]
    );
}

#[test]
fn forgetting_a_repositorys_jobs_keeps_those_of_others() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    queue_jobs(db, "a", &["a1", "a2"]);
    queue_jobs(db, "b", &["b1"]);
    admit(db, "a1");

    let forgotten = forget_all(db, &"a".into()).unwrap();
    assert_eq!(sorted(forgotten), ["a1", "a2"]);
    let left = [QueueState::Queued, QueueState::Starting]
        .map(|state| handles(&in_state(db, state, None).unwrap()).join(","));
    assert_eq!(left, ["b1", ""]);
}

#[test]
fn forgetting_the_unlisted_jobs_keeps_the_listed_and_the_admitted() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    queue_jobs(db, "a", &["listed", "unlisted", "admitted"]);
    queue_jobs(db, "b", &["other"]);
    admit(db, "admitted");

    let listed = HashSet::from(["listed".to_owned()]);
    let unlisted = forget_unlisted(db, &"a".into(), &listed).unwrap();
    let kept = HashSet::from(["listed".into(), "admitted".into()]);
    assert_eq!(unlisted.kept, kept);
    assert_eq!(sorted(unlisted.forgotten), ["unlisted"]);
    let waiting = in_state(db, QueueState::Queued, None).unwrap();
    assert_eq!(handles(&waiting), ["listed", "other"]);
}

#[test]
fn a_job_entry_names_the_space_recorded_for_it() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    queue_jobs(db, "a", &["a1"]);
    queue_jobs(db, "b", &["b1"]);
    let waiting = in_state(db, QueueState::Queued, None).unwrap();

    let space = space_of(db, &waiting[0].id).unwrap();
    assert_eq!(space, Some(SpaceId::from("a1")));
    let all = spaces(db).unwrap();
    assert_eq!(all, HashSet::from(["a1".into(), "b1".into()]));
}
