use super::*;

#[tokio::test(start_paused = true)]
async fn a_step_is_taken_once_before_it_expires() {
    let pending = Pending::lasting(Duration::from_secs(60));
    let token = pending.keep("first").unwrap();
    assert_eq!(pending.take(&token), Some("first"));
    assert_eq!(pending.take(&token), None);

    let late = pending.keep("late").unwrap();
    tokio::time::advance(Duration::from_secs(61)).await;
    assert_eq!(pending.take(&late), None);
    assert_eq!(pending.take("never given"), None);
}
