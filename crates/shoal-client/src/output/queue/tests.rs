use super::*;

#[test]
fn a_command_waiting_for_memory_names_whose_runs_estimated_it() {
    let estimate = CommandEstimate {
        memory: 4 << 30,
        source: EstimateSource::Family,
    };
    let memory = HeldBy::Memory {
        needed: 4 << 30,
        left: 1 << 30,
    };
    assert_eq!(
        command_held_label(&memory, Some(&estimate)),
        "memory: needs 4.0 GiB, 1.0 GiB left; estimated from its family's runs"
    );
    assert_eq!(
        command_held_label(&memory, None),
        "memory: needs 4.0 GiB, 1.0 GiB left"
    );
    assert_eq!(
        command_held_label(&HeldBy::Disk, Some(&estimate)),
        "low disk space"
    );
}

#[test]
fn an_upstream_limit_names_its_model_and_upstream_when_it_knows_them() {
    let until = shoal_protocol::time::UnixTime::from_seconds(1_700_000_000);
    let limit = |model: Option<&str>, upstream: Option<&str>| HeldBy::UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until,
        model: model.map(str::to_owned),
        upstream: upstream.map(str::to_owned),
        reported_by: None,
        next_probe: None,
    };
    let at = until.local_minutes();
    assert_eq!(
        held_by_label(&limit(Some("glm-5.3"), Some("https://gateway"))),
        format!("upstream rate limited on glm-5.3 at https://gateway until {at}")
    );
    assert_eq!(
        held_by_label(&limit(Some("opus"), None)),
        format!("upstream rate limited on opus until {at}")
    );
}

#[test]
fn an_upstream_limit_names_the_machine_that_reported_it_and_its_next_probe() {
    let until = shoal_protocol::time::UnixTime::from_seconds(1_700_000_000);
    let next_probe = shoal_protocol::time::UnixTime::from_seconds(1_699_990_000);
    let limit = HeldBy::UpstreamLimit {
        limit: ServiceLimit::Exhausted,
        until,
        model: None,
        upstream: None,
        reported_by: Some("fedora".into()),
        next_probe: Some(next_probe),
    };
    assert_eq!(
        held_by_label(&limit),
        format!(
            "upstream out of quota until {}, reported by fedora, next probe at {}",
            until.local_minutes(),
            next_probe.local_minutes()
        )
    );
}

fn waiting(blockers: &[&str]) -> QueueEntry {
    let mut entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "launch",
        "repository_id": "repo",
        "name": "ui",
        "agent": "claude",
        "issue_title": null,
        "state": "queued",
        "position": 15,
        "created_at": 0,
        "space_id": "ui",
    }))
    .unwrap();
    entry.blockers = blockers.iter().map(|&blocker| blocker.to_owned()).collect();
    entry
}

#[test]
fn a_queued_agent_names_its_space_only_when_asked_and_joins_its_blockers() {
    let blocked = waiting(&["its setup", "the hub's pool"]);
    assert_eq!(
        queued_in(None, &blocked),
        "Queued claude at position 15, blocked by its setup and the hub's pool"
    );
    assert_eq!(
        queued_in(Some("ui"), &waiting(&[])),
        "Queued claude in ui at position 15"
    );
}
