use super::*;

#[test]
fn only_the_checked_remote_thread_can_receive_edits_or_lose_its_selection() {
    let checked = RemoteThread::sample();
    let selected = EditThread::Remote(checked.clone());
    assert_eq!(
        EditCheck::Open(checked.clone()).assignment(Some(selected.clone())),
        Assignment::Assign(selected.clone())
    );
    assert_eq!(
        EditCheck::Stale(checked.clone()).assignment(Some(selected.clone())),
        Assignment::Clear
    );
    assert_eq!(
        EditCheck::Unavailable.assignment(Some(selected)),
        Assignment::Skip
    );
    let mut other = checked.clone();
    other.space_id = "another".into();
    for changed in [
        None,
        Some(EditThread::Local(checked.id)),
        Some(EditThread::Remote(other)),
    ] {
        assert_eq!(
            EditCheck::Open(checked.clone()).assignment(changed.clone()),
            Assignment::Skip
        );
        assert_eq!(
            EditCheck::Stale(checked.clone()).assignment(changed),
            Assignment::Skip
        );
    }
}
