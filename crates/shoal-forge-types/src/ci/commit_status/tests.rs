use super::*;

#[test]
fn each_check_state_shows_exactly_one_status_state() {
    for &check in CheckState::ALL {
        let shown: Vec<StatusState> = [
            StatusState::Pending,
            StatusState::Success,
            StatusState::Failure,
        ]
        .into_iter()
        .filter(|state| state.shows(check))
        .collect();
        assert_eq!(shown.len(), 1, "{check:?} shows {shown:?}");
    }
}

#[test]
fn a_cancelled_check_shows_failure() {
    assert!(StatusState::Failure.shows(CheckState::Cancelled));
    assert!(StatusState::Pending.shows(CheckState::Waiting));
    assert!(StatusState::Success.shows(CheckState::Success));
}
