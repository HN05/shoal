use super::*;
use crate::resources::{Definition, ResourceConfig, ResourceStatus, Scope};
use crate::sections::Content;

fn member(kind: ResourceKind) -> ResourceConfig {
    ResourceConfig {
        kind,
        ..ResourceConfig::default()
    }
}

fn status(name: &str, kind: ResourceKind) -> ResourceStatus {
    ResourceStatus {
        kind,
        readers: 0,
        writers: 0,
        read_available: true,
        write_available: true,
        name: name.to_owned(),
        capacity: 1,
        used: 0,
        available: 1,
    }
}

/// A pool of a lock and a repository, one of whose two permits is in use.
fn pools() -> (Vec<OfferedPool>, Vec<OfferedPool>) {
    let members = [
        ("alpha", ResourceKind::Semaphore),
        ("docs", ResourceKind::Repo),
    ];
    let configured = crate::resources::Catalog {
        pools: vec![CatalogPool {
            name: "mixed".to_owned(),
            scope: Scope::Global,
            definition: Definition {
                capacity: 2,
                reason: None,
                resources: (members.iter())
                    .map(|(name, kind)| ((*name).to_owned(), member(*kind)))
                    .collect(),
            },
        }],
    };
    let now = Overview {
        pools: vec![PoolStatus {
            name: "mixed".to_owned(),
            scope: Scope::Global,
            capacity: 2,
            used: 1,
            available: 1,
            configuration_matches: true,
            resources: (members.iter())
                .map(|(name, kind)| status(name, *kind))
                .collect(),
        }],
        leases: Vec::new(),
    };
    Catalog::pools(configured, &now)
}

fn catalog() -> Catalog {
    let (resources, repos) = pools();
    Catalog {
        ports: Some(PortChoices {
            start: 49152,
            end: 65535,
            on_conflict: ConflictPolicy::default(),
            configured: ["web", "api"]
                .map(|name| (name.to_owned(), PortDefinition::default()))
                .into(),
        }),
        resources: Some(resources),
        repos: Some(repos),
        secrets: Some(Vec::new()),
        ..Catalog::default()
    }
}

#[test]
fn a_pool_of_locks_and_repositories_offers_the_members_of_each_kind() {
    let (locks, repos) = pools();
    for (offered, member) in [(locks, "alpha"), (repos, "docs")] {
        let [pool] = offered.as_slice() else {
            panic!("{offered:?}");
        };
        let members: Vec<&String> = pool.pool.definition.resources.keys().collect();
        assert_eq!(members, [member]);
        let usage = pool.usage.as_ref().map(|usage| {
            let used: Vec<&str> = (usage.resources.iter())
                .map(|used| used.name.as_str())
                .collect();
            (usage.available, used)
        });
        assert_eq!(usage, Some((1, vec![member])));
    }
}

#[test]
fn a_kind_and_a_name_narrow_a_catalog() {
    let narrowed = |entry| {
        let part = CatalogPart::parse(entry).and_then(|part| catalog().part(part));
        part.map(|part| (part.only, part.ports.is_some(), part.names()))
    };
    let names = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        narrowed("ports"),
        Ok((Some(LeaseKind::Ports), true, names(&["api", "web"])))
    );
    assert_eq!(
        narrowed("ports/web"),
        Ok((Some(LeaseKind::Ports), true, names(&["web"])))
    );
    assert_eq!(
        narrowed("resources/mixed"),
        Ok((Some(LeaseKind::Resources), false, names(&["mixed"])))
    );
    assert_eq!(
        narrowed("ports/db"),
        Err(names(&["ports/api", "ports/web"]))
    );
    assert_eq!(
        narrowed("devices"),
        Err(names(&[
            "ports",
            "sims",
            "containers",
            "resources",
            "repos",
            "secrets"
        ]))
    );
}

#[test]
fn history_holds_the_requests_for_simulators_alone() {
    let history = || Content::History {
        requests: Vec::new(),
    };
    assert!(history().entry("sims").is_ok());
    assert_eq!(
        history().entry("ports").err(),
        Some(vec!["sims".to_owned()])
    );
}
