use super::*;
use crate::queue::state::Measured;
use shoal_protocol::runs::CommandKey;

fn oneshot(id: &str, repository: &str, kind: MeasuredKind) -> WaitingOneShot {
    WaitingOneShot {
        id: id.to_owned().into(),
        repository: repository.into(),
        serving: None,
        work: OneShotWork::Measured(Measured {
            kind,
            estimate: None,
            per_job: None,
        }),
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: crate::time::UnixTime::from_seconds(0),
        after_stop: false,
        resume: false,
        profile: None,
    }
}

fn warming(task: &str, cache: &str) -> MeasuredKind {
    MeasuredKind::SeedBuild {
        space: task.into(),
        cache: cache.into(),
    }
}

#[test]
fn the_awaited_seed_builds_of_the_entrys_repository_start_first() {
    let oneshots = [
        oneshot(
            "command",
            "repo",
            MeasuredKind::Command(CommandKey::Named("test".into())),
        ),
        oneshot("other seed", "other", warming("other task", "target")),
        oneshot("target", "repo", warming("task", "target")),
        oneshot("node", "repo", warming("node task", "node")),
        oneshot("go", "repo", warming("go task", "go")),
    ];
    let awaited = ["target".to_owned(), "go".to_owned()];

    let seeds = waiting_seed_builds(&oneshots, &"repo".into(), &awaited);

    let expected: Vec<QueueEntryId> = vec!["target".to_owned().into(), "go".to_owned().into()];
    assert_eq!(seeds, expected);
}

#[test]
fn no_seed_build_starts_for_a_repository_without_one() {
    let oneshots = [oneshot(
        "command",
        "repo",
        MeasuredKind::Command(CommandKey::Named("test".into())),
    )];
    let awaited = ["target".to_owned()];

    let seeds = waiting_seed_builds(&oneshots, &"repo".into(), &awaited);

    assert_eq!(seeds, Vec::<QueueEntryId>::new());
}
