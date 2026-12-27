use super::*;
use shoal_protocol::{
    rank::{QueueRank, Tier},
    runs::CommandKey,
};

fn oneshot(id: &str, repository: &str, kind: MeasuredKind) -> WaitingOneShot {
    WaitingOneShot {
        id: id.to_owned().into(),
        repository: repository.into(),
        serving: None,
        work: OneShotWork::Measured(Measured {
            kind,
            estimate: None,
            per_job: None,
            needs: Default::default(),
            exclusive: Vec::new(),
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

fn awaiting(caches: &[&str]) -> Vec<AwaitedWarming> {
    let awaited = |cache: &&str| AwaitedWarming {
        cache: (*cache).into(),
        until: None,
    };
    caches.iter().map(awaited).collect()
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
    let awaited = awaiting(&["target", "go"]);

    let seeds = waiting_seed_builds(&oneshots, &[], &"repo".into(), &awaited);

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
    let awaited = awaiting(&["target"]);

    let seeds = waiting_seed_builds(&oneshots, &[], &"repo".into(), &awaited);

    assert_eq!(seeds, Vec::<QueueEntryId>::new());
}

#[test]
fn the_seed_builds_an_awaited_one_waits_for_start_in_its_place() {
    let oneshots = [
        oneshot("generated", "repo", warming("generated task", "generated")),
        oneshot("target", "repo", warming("task", "target")),
        oneshot("tools", "repo", warming("tools task", "tools")),
    ];
    let ranked = |id: &str, awaits: &[&str]| Ranked {
        id: id.to_owned().into(),
        name: id.into(),
        rank: QueueRank {
            priority: Default::default(),
            priority_from: None,
            tier: Tier::New,
            tier_from: None,
            shared_areas: Vec::new(),
            last: None,
        },
        base: Tier::New,
        awaits: awaiting(awaits),
    };
    let ranked = [
        ranked("generated", &["target", "tools"]),
        ranked("target", &["tools"]),
        ranked("tools", &[]),
    ];

    let awaited = awaiting(&["generated"]);
    let seeds = waiting_seed_builds(&oneshots, &ranked, &"repo".into(), &awaited);

    assert_eq!(seeds, [QueueEntryId::from("tools".to_owned())]);
}
