use std::time::Duration;

use super::*;

#[tokio::test(start_paused = true)]
async fn the_summary_lists_the_most_held_method_first_with_its_oldest_request() {
    let running = Arc::new(Running::new(2));
    let _status = running.start("status".into()).ok();
    let _first = running.start("agent_updates".into()).ok();
    tokio::time::advance(Duration::from_secs(90)).await;
    let _second = running.start("agent_updates".into()).ok();
    assert_eq!(
        running.summary(),
        "2 agent_updates (oldest 1m 30s), 1 status (oldest 1m 30s)"
    );
}

#[tokio::test(start_paused = true)]
async fn a_finished_request_leaves_the_summary() {
    let running = Arc::new(Running::new(2));
    drop(running.start("status".into()).ok());
    assert_eq!(running.summary(), "");
}

#[test]
fn a_method_at_its_share_is_refused_while_others_start() {
    let running = Arc::new(Running::new(2));
    let first = running.start("inspect_workspace".into()).ok();
    let _second = running.start("inspect_workspace".into()).ok();
    let refusals = [(), ()].map(|()| running.start("inspect_workspace".into()).err());
    // Only the first refusal since the method last started is news.
    assert!(matches!(
        refusals,
        [
            Some(AtShare { first: true }),
            Some(AtShare { first: false })
        ]
    ));
    assert!(running.start("list_spaces".into()).is_ok());
    drop(first);
    let _third = running.start("inspect_workspace".into()).ok();
    assert!(matches!(
        running.start("inspect_workspace".into()),
        Err(AtShare { first: true })
    ));
}
