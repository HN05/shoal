use super::*;

#[test]
fn a_refused_control_names_the_coordinating_space() {
    let coordinator = ThreadSpace {
        id: SpaceId::from("lead".to_owned()),
        name: Some("lead".parse().unwrap()),
        number: Some(4.into()),
    };
    let refused = coordinating(unreached(&12), Some(&coordinator));
    assert!(
        refused.ends_with("; space s4 lead coordinates it"),
        "{refused}"
    );
}

#[test]
fn a_refused_control_of_a_top_level_space_names_the_user() {
    let refused = coordinating(unreached(&12), None);
    assert!(refused.ends_with("; the user coordinates it"), "{refused}");
}

/// The refusal `ensure_reaches` gives a top-level chat whose `--permission`
/// gives `assignments` that asks to control `target` of a tree beside it,
/// the child of `lead` there or `lead` itself.
async fn control_refused(assignments: &[&str], child: bool) -> String {
    let fixture = crate::stand_in::Fixture::in_no_hub(|_| {}).await;
    let lead = fixture.chat("lead", "chat", None, None).await;
    // The nearest space above that runs its agent coordinates a space.
    fixture.run_agent(&lead.id);
    let worker = fixture.chat("worker", "chat", None, Some(&lead.id)).await;
    let other = fixture.chat("other", "chat", None, None).await;
    fixture.give(&other.id, assignments);
    let target = if child { worker } else { lead };
    let caller = Caller::of_space(other.id.clone());
    let refused = (fixture.coordination)
        .ensure_reaches(&*fixture, &caller, &target, Question::Control)
        .await
        .unwrap_err();
    format!("{refused:#}")
}

#[tokio::test]
async fn a_refusal_to_control_a_read_space_names_its_coordinator() {
    let refused = control_refused(&["control_any_space=deny"], true).await;
    assert!(refused.ends_with(" lead coordinates it"), "{refused}");
}

#[tokio::test]
async fn a_refusal_to_control_a_read_top_level_space_names_the_user() {
    let refused = control_refused(&["control_any_space=deny"], false).await;
    assert!(refused.ends_with("; the user coordinates it"), "{refused}");
}

#[tokio::test]
async fn a_refusal_to_control_an_unread_space_names_no_coordinator() {
    let assignments = ["control_any_space=deny", "read_any_space=deny"];
    let refused = control_refused(&assignments, true).await;
    assert!(!refused.contains("coordinates"), "{refused}");
}

/// The refusal `ensure_removes_worktree` gives a top-level chat whose
/// `--permission` gives `assignments` to remove a worktree a space beside
/// it holds, which the chat reads when `reading`.
async fn removal_refused(assignments: &[&str], reading: bool) -> anyhow::Error {
    let fixture = crate::stand_in::Fixture::in_no_hub(|_| {}).await;
    let holder = fixture.chat("holder", "chat", None, None).await;
    let remover = fixture.chat("remover", "chat", None, None).await;
    let worktree = WorktreeId::from("w".to_owned());
    fixture.accesses(&holder.id, &worktree, (Access::Write, true));
    if reading {
        fixture.accesses(&remover.id, &worktree, (Access::Read, false));
    }
    fixture.give(&remover.id, assignments);
    let caller = Caller::of_space(remover.id.clone());
    (fixture.coordination)
        .ensure_removes_worktree(&*fixture, &caller, &worktree)
        .await
        .unwrap_err()
}

#[tokio::test]
async fn removing_a_worktree_a_space_outside_reach_holds_is_refused() {
    let refused = removal_refused(&["control_any_space=deny"], true).await;
    assert!(
        format!("{refused:#}").contains("spaces you cannot control hold worktree w"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn removing_a_worktree_a_space_outside_reach_holds_asks_to_control_it() {
    let asked = removal_refused(&["control_any_space=propose"], true).await;
    assert!(asked.downcast_ref::<OutsideReach>().is_some(), "{asked:#}");
}

#[tokio::test]
async fn removing_a_worktree_the_caller_cannot_read_is_refused() {
    let assignments = ["read_any_space=deny", "control_any_space=deny"];
    let refused = removal_refused(&assignments, false).await;
    assert!(
        format!("{refused:#}").contains("you cannot read worktree w"),
        "{refused:#}"
    );
}
