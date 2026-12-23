use shoal_forge_types::ci::{JobState, commit_status::StatusState};

use super::status;

#[test]
fn a_candidates_check_counts_as_the_status_its_state_reports() {
    assert_eq!(status(JobState::Waiting), StatusState::Pending);
    assert_eq!(status(JobState::Running), StatusState::Pending);
    assert_eq!(status(JobState::Finished), StatusState::Success);
    assert_eq!(status(JobState::Failed), StatusState::Failure);
    assert_eq!(status(JobState::Cancelled), StatusState::Failure);
}
