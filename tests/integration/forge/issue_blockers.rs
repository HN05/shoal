use super::{Fixture, Forge, json, messages, scoped, writes};

#[test]
fn approval_records_the_proposed_blockers_and_reports_each_outcome() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\nissue_open = 'propose'\n");
    let dependencies = "repos/team/project/issues/40/dependencies/blocked_by";
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": {
            "number": 40, "title": "Release", "state": "open", "labels": [],
        }},
        "GET repos/team/project/issues/12": {"body": {"id": 112, "number": 12}},
        format!("GET {dependencies}?per_page=100&page=1"): {"body": [{
            "id": 113, "number": 13, "repository_url": "https://api.github.com/repos/team/project",
        }]},
        format!("POST {dependencies}"): {"status": 201, "body": {}},
    }));
    let open = ["issue", "open", "--title", "Release"];
    let plain = scoped(&fixture, &open);
    let existing = format!("{}/issues/13", fixture.web);
    let pull = format!("{}/pull/14", fixture.web);
    let blockers = [
        "--blocker",
        "i12",
        "--blocker",
        &existing,
        "--blocker",
        &pull,
    ];
    let proposal = scoped(&fixture, &[&open[..], &blockers].concat());
    assert!(proposal.get("warnings").is_none(), "{proposal}");
    let request = &proposal["proposed"];
    assert_ne!(request["selector"], plain["proposed"]["selector"]);
    assert_eq!(
        request["specification"]["blockers"],
        json!(["12", existing, pull])
    );
    assert!(writes(&fixture).is_empty());
    let id = request["selector"].as_str().unwrap();
    let approved = fixture.ok(&["approvals", "--approve", id]);
    assert_eq!(approved["status"], "approved", "{approved}");
    let changes = writes(&fixture);
    assert_eq!(
        changes[0][0], "POST repos/team/project/issues",
        "{changes:?}"
    );
    assert_eq!(
        changes[1],
        json!([format!("POST {dependencies}"), {"issue_id": 112}]),
        "{changes:?}"
    );
    let told = messages(&fixture).join("\n");
    assert!(
        told.contains("/issues/12: recorded as a dependency"),
        "{told}"
    );
    assert!(
        told.contains(&format!("{existing}: already recorded")),
        "{told}"
    );
    assert!(
        told.contains(&format!("{pull}: listed in the Blocked by section")),
        "{told}"
    );
}
