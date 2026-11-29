use std::pin::pin;

use futures_util::poll;

use super::*;

#[tokio::test]
async fn a_space_s_next_upload_waits_for_the_one_under_way() {
    let uploads = Uploads::default();
    let (plan, fix) = (
        SpaceId::from("plan".to_owned()),
        SpaceId::from("fix".to_owned()),
    );
    let under_way = uploads.one_at_a_time(&plan).await;
    let mut next = pin!(uploads.one_at_a_time(&plan));
    assert!(poll!(next.as_mut()).is_pending());
    // Another space's upload goes on meanwhile.
    drop(uploads.one_at_a_time(&fix).await);
    drop(under_way);
    next.await;
}
