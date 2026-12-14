use super::*;

#[test]
fn only_a_new_assignment_of_an_existing_item_delivers_the_item() {
    let id = SpaceId::from("worker");
    let issue: ItemRef = "https://github.com/team/repo/issues/1".parse().unwrap();
    let items = vec![issue.clone()];
    let started = FollowUps::call(FollowUp::StartWatches(id.clone(), items.clone()));
    assert_eq!(
        Origin::Created.follow_ups(&id, items.clone(), true),
        started
    );
    assert_eq!(
        Origin::Existing.follow_ups(&id, items.clone(), false),
        started
    );
    assert_eq!(
        Origin::Existing.follow_ups(&id, vec![], true),
        FollowUps::default()
    );
    assert_eq!(
        Origin::Existing.follow_ups(&id, items, true),
        started.then(FollowUp::DeliverAssignment(id, issue)),
    );
}

#[test]
fn an_unreadable_assignment_reports_how_to_read_it_later() {
    let issue = "https://github.com/team/repo/issues/1".parse().unwrap();
    let update = assignment_update(&issue, Err(anyhow::anyhow!("offline")), "delivery".into());
    assert_eq!(update.kind, UpdateKind::LookupFailed);
    let message = update.message;
    assert!(message.contains("offline"), "{message}");
    assert!(
        message.contains(&format!("shoal view {issue}")),
        "{message}"
    );
}

#[test]
fn an_agent_waiting_to_resume_gets_the_assignment_but_a_new_launch_gets_its_subject() {
    let id = SpaceId::from("worker");
    let waiting = OwnAgents::new([], [id.clone()]);
    assert!(!needs_assignment(&waiting, &id, true));
    assert!(needs_assignment(&waiting, &id, false));
    assert!(!needs_assignment(&OwnAgents::default(), &id, false));
    let running = OwnAgents::new([id.clone()], []);
    assert!(needs_assignment(&running, &id, true));
}
