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

fn proposed_label_edit() -> ApprovalRequest {
    serde_json::from_value(serde_json::json!({
        "space_number": 1, "item": 2, "space_id": "workspace-id", "space": "worker",
        "target": "label", "name": "type/bug", "reason": "",
        "specification": {
            "repository": "https://git.example.com/owner/repo",
            "change": {"edit": {
                "current": {"id": 4, "label": {"name": "type/bug", "description": "Broken",
                    "color": "#d73a4a", "exclusive": false, "source": "repository"}},
                "edit": {"name": "type/defect", "exclusive": true}
            }},
            "result": {"name": "type/defect", "description": "Broken", "color": "#d73a4a",
                "exclusive": true, "source": "repository"}
        },
        "lifetime": "lease", "status": "pending", "created_at": 123, "active": true
    }))
    .unwrap()
}

#[test]
fn a_label_proposal_shows_its_repository_the_current_label_and_the_result() {
    let request = proposed_label_edit();
    assert_eq!(
        request.subject(),
        "rename label \"type/bug\" to \"type/defect\""
    );
    assert_eq!(
        details(&request),
        [
            "Repository: https://git.example.com/owner/repo",
            "Change: edit",
            "Current: type/bug (#d73a4a): Broken",
            "Result: type/defect (#d73a4a, exclusive): Broken",
        ]
    );
}

#[test]
fn a_label_deletion_proposal_shows_both_counts_and_warns_about_closed_items() {
    let request: ApprovalRequest = serde_json::from_value(serde_json::json!({
        "space_number": 1, "item": 3, "space_id": "workspace-id", "space": "worker",
        "target": "label", "name": "type/bug", "reason": "",
        "specification": {
            "repository": "https://git.example.com/owner/repo",
            "change": {"delete": {
                "label": {"id": 4, "label": {"name": "type/bug", "description": "Broken",
                    "color": "#d73a4a", "exclusive": false, "source": "repository"}},
                "uses": {"open_issues": 0, "open_prs": 2}
            }}
        },
        "lifetime": "lease", "status": "pending", "created_at": 123, "active": true
    }))
    .unwrap();
    assert_eq!(request.subject(), "delete label \"type/bug\"");
    assert_eq!(
        details(&request),
        [
            "Repository: https://git.example.com/owner/repo",
            "Change: delete",
            "Current: type/bug (#d73a4a): Broken",
            "Open issues: 0",
            "Open PRs: 2, drafts included",
            "Closed items: lose the label too",
        ]
    );
}
