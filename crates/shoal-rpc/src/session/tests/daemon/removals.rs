use super::*;

#[tokio::test]
async fn a_space_goes_as_planned_and_refuses_work_saved_after_the_plan() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let other = SpaceSelector::Number(second.number).to_string();
    let mut user = fixture.client(fixture.user()).await;

    let planned = (user.result("shoal/spaces/plan_removal", json!({"space": other}))).await;
    let notes = second.repository.worktree.path.join("notes.md");
    std::fs::write(&notes, "unsaved\n").unwrap();
    let stale = json!({"plan": planned["plan"], "wait": true});
    let refused = user.call("shoal/spaces/remove", stale).await;
    let all = json!({"plan": {"space": planned["plan"]["space"], "confirmed": "all"}});
    let unchecked = user.call("shoal/spaces/remove", all).await;
    let replanned = (user.result("shoal/spaces/plan_removal", json!({"space": other}))).await;
    let confirmed = json!({"plan": replanned["plan"], "wait": true});
    let removed = user.result("shoal/spaces/remove", confirmed).await;

    conforms(&planned, "shoal/spaces/plan_removal");
    assert_eq!(planned["kind"], "space", "{planned}");
    assert_eq!(planned["check"]["worktree"]["dirty"], false, "{planned}");
    assert_eq!(error_code(&refused).1, Some("unsaved_work"), "{refused}");
    assert_eq!(
        error_code(&unchecked).0,
        codes::INVALID_PARAMS,
        "{unchecked}"
    );
    assert_eq!(replanned["check"]["worktree"]["dirty"], true, "{replanned}");
    conforms(&removed, "shoal/spaces/remove");
    assert_eq!(removed["kind"], "finished", "{removed}");
    assert_eq!(removed["removal"]["removed"], true, "{removed}");
    assert!(!second.repository.worktree.path.exists());
}
