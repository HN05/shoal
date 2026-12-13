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
