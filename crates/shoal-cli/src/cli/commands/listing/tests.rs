use super::*;

fn filter(repository: Option<&str>, origin: Option<&str>) -> ListFilter {
    ListFilter {
        repository: repository.map(Into::into),
        origin: origin.map(Into::into),
        statuses: Vec::new(),
    }
}

/// An entry of the repository `repository`, on this machine when `here`,
/// else on another whose repository has `origin`.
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
