use shoal_ids::member_ids::MemberId;

use super::{LONGEST_RECONNECT, Link, UNSEALED_ALERT_EVERY, UnsealedAlert, reconnects, unlinked};
use crate::{MAX_SHOWN_TEXT_BYTES, membership::LinkNumber, test_support::linked};

#[test]
fn a_link_keeps_its_problem_bounded_whatever_the_other_side_sent() {
    let link = Link::default();
    let welcome = format!(
        "expected the hub's welcome, not Welcome {{ name: {:?} }}",
        "x".repeat(1 << 20)
    );
    link.down(Some(welcome));
    let problem = link.state.borrow().problem.clone().unwrap();
    assert!(problem.len() <= MAX_SHOWN_TEXT_BYTES, "{}", problem.len());
}

#[tokio::test(start_paused = true)]
async fn the_user_hears_of_unsealed_refusals_at_most_once_a_while() {
    let alert = UnsealedAlert::default();
    assert!(alert.due());
    assert!(!alert.due());
    tokio::time::advance(UNSEALED_ALERT_EVERY).await;
    assert!(alert.due());
}

#[test]
fn a_member_whose_link_is_down_refuses_as_unreachable() {
    use crate::refusal::Reason;
    let reason = |joined, problem: Option<&str>| {
        let refused = unlinked(joined, problem.map(str::to_owned));
        Reason::of(&refused.into())
    };
    assert_eq!(reason(true, None), Some(Reason::MachineUnreachable));
    let refused = Some("connection reset");
    assert_eq!(reason(true, refused), Some(Reason::MachineUnreachable));
    assert_eq!(reason(false, None), Some(Reason::NotFound));
}

#[tokio::test]
async fn a_call_as_a_member_goes_only_over_a_link_open_as_that_member() {
    let link = Link::default();
    let laptop = MemberId::from("laptop".to_owned());
    link.serve(linked().opener, LinkNumber(1), laptop.clone());

    assert!(link.calls_as(&laptop).is_some());
    // A member a leave forgot, whose link the loop has yet to end.
    assert!(link.calls_as(&MemberId::from("desk".to_owned())).is_none());
}

#[tokio::test]
async fn a_reader_waits_for_the_first_attempt_to_open_the_link_to_end() {
    let link = std::sync::Arc::new(Link::default());
    link.attempt();
    let reader = link.clone();
    let waiting = tokio::spawn(async move { reader.opened_or_failed().await });
    tokio::task::yield_now().await;
    assert!(
        !waiting.is_finished(),
        "the reader went on while the link opened"
    );
    link.down(Some("connection refused".into()));
    waiting.await.unwrap();
}

#[tokio::test]
async fn a_reader_does_not_wait_out_a_retry_of_a_link_that_failed() {
    let link = Link::default();
    link.down(Some("connection refused".into()));
    link.attempt();
    link.opened_or_failed().await;
}

#[tokio::test]
async fn a_reader_does_not_wait_for_a_link_that_never_opens() {
    let link = Link::default();
    link.opened_or_failed().await;
    link.attempt();
    link.down(None);
    link.opened_or_failed().await;
}

#[test]
fn no_wait_before_opening_a_link_again_outlasts_the_longest() {
    let mut delays = shoal_retry::Delays::new(reconnects());
    let longest = (0..1000).map(|_| delays.take()).max().unwrap();
    assert!(longest <= LONGEST_RECONNECT, "{longest:?}");
}
