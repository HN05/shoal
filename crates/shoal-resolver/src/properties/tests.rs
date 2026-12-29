use serde_json::json;
use shoal_forge_types::activity::status::PrStatus;
use shoal_forge_types::items::link::LinkKind;
use shoal_protocol::status_lines::{Line, PrLine};
use shoal_selectors::Kind;

use super::*;

fn line(json: serde_json::Value) -> Held {
    Held::Line(serde_json::from_value::<Line>(json).unwrap())
}

#[test]
fn a_machine_line_holds_its_memory_only_where_the_machine_reported_it() {
    let reported = line(json!({
        "kind": "machine", "name": "desk", "online": true, "agents": 2, "memory_free": 1024,
    }));
    assert_eq!(
        reported.value(Property::MemoryFree).unwrap(),
        Some(Value::Bytes(1024))
    );
    assert_eq!(
        reported.value(Property::State).unwrap(),
        Some(Value::Text("online".into()))
    );
    assert_eq!(
        reported.value(Property::Agents).unwrap(),
        Some(Value::Number(2))
    );
    let silent = line(json!({"kind": "machine", "name": "desk", "online": false, "agents": 0}));
    assert_eq!(silent.value(Property::MemoryFree).unwrap(), None);
}

#[test]
fn a_pr_line_holds_its_title_checks_and_conflicts() {
    let pr = pr_failing(
        &[],
        json!({"state": "open", "checks": {"state": "failed", "names": ["lint"]}, "conflicts": true}),
    );
    assert_eq!(
        pr.value(Property::Title).unwrap(),
        Some(Value::Text("Fix login".into()))
    );
    assert_eq!(
        pr.value(Property::Checks).unwrap(),
        Some(Value::Text("failed".into()))
    );
    assert_eq!(
        pr.value(Property::Conflicted).unwrap(),
        Some(Value::Bool(true))
    );
    assert_eq!(pr.value(Property::Decision).unwrap(), None);
}

#[test]
fn a_repository_holds_its_name_alone() {
    let repository = Held::Repository {
        name: "shoal".into(),
    };
    assert_eq!(
        repository.value(Property::Name).unwrap(),
        Some(Value::Text("shoal".into()))
    );
    assert_eq!(repository.value(Property::State).unwrap(), None);
}

/// A PR whose status read `failed` for "HTTP 500".
fn pr_failing(failed: &[StatusRead], state: serde_json::Value) -> Held {
    let mut status = PrStatus::new(crate::stand_in::url(LinkKind::Pr, 42), None);
    for read in failed {
        status.fail(*read, "HTTP 500".to_owned());
    }
    let line: PrLine =
        serde_json::from_value(json!({"title": "Fix login", "state": state})).unwrap();
    Held::Pr(ReadPr {
        conflicts: Some(line.state.conflicts),
        line,
        failed: status.failed,
    })
}

#[test]
fn a_failed_read_makes_only_the_properties_it_gives_unknown() {
    let unknown = |failed: &[StatusRead]| -> Vec<Property> {
        let pr = pr_failing(failed, json!({"state": "open"}));
        (Property::of(Kind::Pr).iter().copied())
            .filter(|property| pr.value(*property).is_err())
            .collect()
    };
    assert_eq!(unknown(&[]), []);
    assert_eq!(unknown(&[StatusRead::Checks]), [Property::Checks]);
    assert_eq!(unknown(&[StatusRead::Reviews]), [Property::Decision]);
    let without_pull = unknown(&[StatusRead::Pull]);
    assert!(!without_pull.contains(&Property::Title), "{without_pull:?}");
    for property in [
        Property::State,
        Property::Checks,
        Property::Decision,
        Property::Conflicted,
    ] {
        assert!(without_pull.contains(&property), "{property}");
    }
}

#[test]
fn a_failed_check_is_known_though_others_were_not_read() {
    let checks = |checks: serde_json::Value| {
        let state = json!({"state": "open", "checks": checks});
        pr_failing(&[StatusRead::Checks], state).value(Property::Checks)
    };
    let failed = checks(json!({"state": "failed", "names": ["lint"]}));
    assert_eq!(failed.unwrap(), Some(Value::Text("failed".into())));
    let error = checks(json!({"state": "passed"})).unwrap_err();
    assert_eq!(error.to_string(), "checks is unknown: HTTP 500");
}
