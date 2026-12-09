use shoal_protocol::hub::rollouts::Stage;

use super::reported;
use crate::rollouts::decide::Staging;

#[test]
fn a_staged_release_too_old_for_the_state_here_cannot_follow() {
    assert_eq!(
        reported(Staging::Staged { schema: 9 }, 10),
        Stage::CantRead { state: 10 }
    );
    assert_eq!(reported(Staging::Staged { schema: 10 }, 10), Stage::Staged);
}
