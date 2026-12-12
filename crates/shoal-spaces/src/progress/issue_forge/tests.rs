use shoal_forge_types::items::{dependency::Dependency, reference::ItemRef};

use super::*;

#[test]
fn a_listed_dependency_matches_its_blocker_by_repository_and_number() {
    let listed = |url: &str| Dependency {
        blocker: url.parse().unwrap(),
        open: true,
        id: None,
    };
    let stored: ItemRef = "https://github.com/team/app/issues/12".parse().unwrap();
    assert!(blocks(
        &listed("https://github.com/Team/App/issues/12"),
        &stored
    ));
    assert!(blocks(
        &listed("https://github.com/team/app/pull/12"),
        &stored
    ));
    assert!(!blocks(
        &listed("https://github.com/team/app/issues/13"),
        &stored
    ));
    assert!(!blocks(
        &listed("https://github.com/team/web/issues/12"),
        &stored
    ));
}

/// What this machine, `laptop`, sees of the hub: the spaces of `desktop`
/// and of itself that work the issues `works` lists.
fn hub_view(works: &[(&str, &str)]) -> shoal_protocol::hub::directory::HubView {
    let spaces: Vec<_> = (works.iter())
        .map(|(machine, issue)| {
            serde_json::json!({
                "machine": machine,
                "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
                "id": format!("{machine}-space"),
                "number": 9,
                "name": "work",
                "status": "working",
                "items": [{"url": issue, "role": "assigned"}],
            })
        })
        .collect();
    serde_json::from_value(
        serde_json::json!({"machine": "laptop", "machines": [], "spaces": spaces}),
    )
    .unwrap()
}

#[test]
fn an_issue_a_space_of_another_machine_lists_is_worked_elsewhere() {
    let issue: ItemRef = "https://forge.example/team/app/issues/42".parse().unwrap();
    let elsewhere = hub_view(&[("desktop", "https://FORGE.example/team/app/issues/42")]);
    assert!(works_elsewhere(&elsewhere, &issue));
    let here = hub_view(&[
        ("laptop", issue.url()),
        ("desktop", "https://forge.example/team/app/issues/43"),
    ]);
    assert!(!works_elsewhere(&here, &issue));
}
