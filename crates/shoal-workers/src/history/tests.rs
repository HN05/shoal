use super::*;
use shoal_ids::space_ids::SpaceId;

fn ids<const N: usize>(texts: [&str; N]) -> [SpaceId; N] {
    texts.map(SpaceId::from)
}

#[test]
fn previous_skips_the_current_and_missing_spaces() {
    let spaces = ids(["a", "b", "chat"]);
    let spaces: Vec<&SpaceId> = spaces.iter().collect();
    let mut history = History::default();
    for id in ids(["a", "removed", "chat", "ended", "b"]) {
        history.record("attach", &id);
    }
    assert_eq!(
        history.spaces["attach"],
        ["b", "ended", "chat", "removed", "a"]
    );
    let previous = |current: &[SpaceId]| {
        let current: Vec<&SpaceId> = current.iter().collect();
        history.previous("attach", &spaces, &current)
    };
    assert_eq!(previous(&[]).as_ref().map(SpaceId::as_str), Some("b"));
    assert_eq!(
        previous(&ids(["b"])).as_ref().map(SpaceId::as_str),
        Some("chat")
    );
    assert_eq!(
        previous(&ids(["b", "chat"])).as_ref().map(SpaceId::as_str),
        Some("a")
    );
    let [a, b] = ids(["a", "b"]);
    assert_eq!(
        history
            .previous("attach", &[&a, &b], &[&b])
            .as_ref()
            .map(SpaceId::as_str),
        Some("a")
    );
    assert!(history.previous("cd", &spaces, &[]).is_none());
}

#[test]
fn recording_moves_a_space_to_the_front_and_keeps_the_limit() {
    let mut history = History::default();
    for id in 0..ENTRIES_PER_COMMAND + 2 {
        history.record("attach", &SpaceId::from(id.to_string()));
    }
    history.record("attach", &SpaceId::from("5"));
    let ids = &history.spaces["attach"];
    assert_eq!(ids.len(), ENTRIES_PER_COMMAND);
    assert_eq!(ids[0], "5");
    assert_eq!(ids.iter().filter(|id| *id == "5").count(), 1);
}

#[test]
fn the_previous_worktree_is_the_one_the_last_move_left() {
    let [work, review, removed] = ["work", "review", "removed"].map(WorktreeId::from);
    let mut history = History::default();
    for (left, entered) in [
        (None, &removed),
        (Some(&removed), &work),
        (Some(&work), &review),
    ] {
        for worktree in [left, Some(entered)].into_iter().flatten() {
            history.record_worktree(worktree);
        }
    }
    let reached = [&work, &review];

    assert_eq!(
        history.previous_worktree(&reached, Some(&review)),
        Some(work.clone())
    );
    assert_eq!(
        history.previous_worktree(&reached, Some(&work)),
        Some(review.clone())
    );
    assert_eq!(history.previous_worktree(&reached, None), Some(review));
    assert_eq!(history.previous_worktree(&[&removed], Some(&removed)), None);
}
