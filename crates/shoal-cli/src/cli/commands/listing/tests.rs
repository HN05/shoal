use super::*;

fn filter(repository: Option<&str>, origin: Option<&str>) -> ListFilter {
    ListFilter {
        repository: repository.map(Into::into),
        origin: origin.map(Into::into),
        statuses: Vec::new(),
    }
}

fn listed(here: bool, repository: &str, origin: Option<&str>) -> MachineEntry {
    let entry = serde_json::from_value(serde_json::json!({
        "id": "entry",
        "kind": "launch",
        "repository_id": repository,
        "name": "entry",
        "agent": "claude",
        "issue_title": null,
        "state": "queued",
        "position": 1,
        "created_at": 0,
        "space_id": null,
    }))
    .unwrap();
    MachineEntry {
        machine: None,
        here,
        repository: (!here).then(|| RepositoryOrigin {
            origin: origin.map(Into::into),
            url: None,
            name: repository.into(),
        }),
        entry,
    }
}

#[test]
fn a_repository_filter_keeps_another_machine_s_entries_by_origin() {
    let shoal = filter(Some("shoal"), Some("example.com/shoal"));
    assert!(shoal.keeps_machine_entry(&listed(true, "shoal", None)));
    assert!(!shoal.keeps_machine_entry(&listed(true, "other", None)));
    // The other machine's ID for the repository is its own.
    assert!(shoal.keeps_machine_entry(&listed(false, "r7", Some("example.com/shoal"))));
    assert!(!shoal.keeps_machine_entry(&listed(false, "shoal", Some("example.com/other"))));
    assert!(!shoal.keeps_machine_entry(&listed(false, "shoal", None)));
    assert!(filter(None, None).keeps_machine_entry(&listed(false, "r7", None)));
}

#[test]
fn a_repository_filter_keeps_pooled_starts_of_its_origin_alone() {
    let pooled = |origin: &str| shoal_protocol::model::PooledEntry {
        blockers: Vec::new(),
        id: "pooled".to_owned().into(),
        number: 7.into(),
        name: "pooled".parse().unwrap(),
        task: None,
        repository: Some(RepositoryOrigin {
            origin: Some(origin.into()),
            url: None,
            name: "repo".into(),
        }),
    };
    let filter = filter(Some("repo-a"), Some("example.com/a"));
    assert!(filter.keeps_pooled(&pooled("example.com/a")));
    assert!(!filter.keeps_pooled(&pooled("example.com/b")));
    let unfiltered = super::super::listing::tests::filter(None, None);
    assert!(unfiltered.keeps_pooled(&pooled("example.com/b")));
}

#[test]
fn a_repository_filter_keeps_the_running_builds_of_its_repository_alone() {
    let running = |repository: &str| RunningBuild {
        kind: shoal_protocol::state::QueueKind::Command,
        repository_id: repository.into(),
        space_id: "space".to_owned().into(),
        name: "space".parse().unwrap(),
        runs: Some("test".into()),
        reservation: shoal_protocol::model::Reservation {
            holds: shoal_protocol::byte_counts::ByteCount(0),
            reserves: shoal_protocol::byte_counts::ByteCount(0),
            counted_at: shoal_protocol::model::CountedAt::Estimate,
        },
        end: None,
        machine: None,
        repository: None,
    };
    let shoal = filter(Some("shoal"), Some("example.com/shoal"));
    assert!(shoal.keeps_running(&running("shoal")));
    assert!(!shoal.keeps_running(&running("other")));
    assert!(filter(None, None).keeps_running(&running("other")));
    // Another machine's ID for the repository is its own.
    let elsewhere = |id: &str, origin: Option<&str>| RunningBuild {
        end: None,
        machine: Some(shoal_protocol::hub::Machine {
            id: "m2".into(),
            name: "laptop".into(),
        }),
        repository: origin.map(|origin| RepositoryOrigin {
            origin: Some(origin.into()),
            url: None,
            name: "shoal".into(),
        }),
        ..running(id)
    };
    assert!(shoal.keeps_running(&elsewhere("r7", Some("example.com/shoal"))));
    assert!(!shoal.keeps_running(&elsewhere("shoal", Some("example.com/other"))));
    assert!(!shoal.keeps_running(&elsewhere("shoal", None)));
}
