use super::*;

#[tokio::test(start_paused = true)]
async fn a_step_is_taken_once_before_it_expires() {
    let pending = Pending::lasting(Duration::from_secs(60), MOST_KEPT);
    let token = pending.keep("first").unwrap();
    assert_eq!(pending.take(&token), Some("first"));
    assert_eq!(pending.take(&token), None);

    let late = pending.keep("late").unwrap();
    tokio::time::advance(Duration::from_secs(61)).await;
    assert_eq!(pending.take(&late), None);
    assert_eq!(pending.take("never given"), None);
}

#[test]
fn a_full_store_keeps_no_more() {
    let pending = Pending::lasting(Duration::from_secs(60), 1);
    pending.keep("first").unwrap();
    assert!(pending.keep("second").is_err());
}
