use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::space_ids::SpaceId;

use super::{FollowUp, FollowUps};

fn publish(id: &str) -> FollowUp {
    FollowUp::PublishProgress(SpaceId::from(id))
}

#[test]
fn a_call_added_again_runs_once_where_it_was_first_added() {
    let follow_ups = FollowUps::call(publish("a"))
        .then(FollowUp::RemoveDependencies)
        .then(publish("a"))
        .then(publish("b"));

    let calls = [publish("a"), FollowUp::RemoveDependencies, publish("b")];
    assert_eq!(follow_ups.calls, calls);
}

#[test]
fn joined_follow_ups_keep_both_wakes_and_the_later_calls_the_earlier_lack() {
    let earlier = FollowUps::wake(Wake::Cleanup).then(publish("a"));
    let later = FollowUps::wake(Wake::Agents)
        .then(publish("b"))
        .then(publish("a"));

    let joined = earlier.and(later);

    assert_eq!(joined.wakes, Wakes::from(Wake::Cleanup) | Wake::Agents);
    assert_eq!(joined.calls, [publish("a"), publish("b")]);
}
