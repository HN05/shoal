use shoal_protocol::approvals::ActionSpecification;

use super::*;

fn action(detail: Option<&str>) -> Specification {
    Specification::Action(ActionSpecification {
        action: "add skill notes to source mac".into(),
        repository: None,
        space: None,
        worktree: None,
        detail: detail.map(str::to_owned),
    })
}

#[test]
fn an_actions_detail_shows_below_its_settings() {
    let specification = action(Some("+new line"));
    assert_eq!(shown_body(&specification), Some("+new line"));
    assert_eq!(
        settings(&specification),
        "action=add skill notes to source mac"
    );
}

#[test]
fn an_action_without_detail_shows_no_body() {
    assert_eq!(shown_body(&action(None)), None);
}

fn proposed_issue(blockers: &[&str]) -> ApprovalRequest {
    serde_json::from_value(serde_json::json!({
        "space_number": 1, "item": 1, "space_id": "workspace-id", "space": "worker",
        "target": "issue_open", "name": "issue", "reason": "",
        "specification": {
            "issue": {
                "title": "Release", "body": "", "labels": [], "assignees": [],
                "attachments": [], "milestone": null
            },
            "link": false, "blockers": blockers
        },
        "lifetime": "lease", "status": "pending", "created_at": 123, "active": true
    }))
    .unwrap()
}

#[test]
fn the_approval_list_picker_and_prompt_show_each_proposed_blocker() {
    let pull = "https://git.example.com/owner/repo/pulls/30";
    let request = proposed_issue(&["12", pull]);
    let blockers = format!("12, {pull}");
    assert_eq!(details(&request), [format!("Blockers: {blockers}")]);
    let picker = about(&request);
    assert!(
        picker.contains(&format!("blocked by {blockers}")),
        "{picker}"
    );
    let prompt = detail_rows(&request)
        .into_iter()
        .find_map(|[label, value]| (label.0 == "Blockers").then_some(value.0));
    assert_eq!(prompt, Some(blockers));
}

#[test]
fn an_issue_without_blockers_omits_the_blocker_field() {
    assert_eq!(proposed_blockers(&proposed_issue(&[])), None);
}
