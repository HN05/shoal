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

#[test]
fn the_seed_build_of_the_entrys_repository_starts_first() {
    let oneshots = [
        oneshot(
            "command",
            "repo",
            MeasuredKind::Command(CommandKey::Named("test".into())),
        ),
        oneshot(
            "other seed",
            "other",
            MeasuredKind::SeedBuild("other task".into()),
        ),
        oneshot("seed", "repo", MeasuredKind::SeedBuild("task".into())),
    ];

    let seed = waiting_seed_build(&oneshots, &"repo".into());

    assert_eq!(seed, Some("seed".to_owned().into()));
}

#[test]
fn no_seed_build_starts_for_a_repository_without_one() {
    let oneshots = [oneshot(
        "command",
        "repo",
        MeasuredKind::Command(CommandKey::Named("test".into())),
    )];

    assert_eq!(waiting_seed_build(&oneshots, &"repo".into()), None);
}
