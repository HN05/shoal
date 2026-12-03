use super::ForgeMemories;
use futures_util::FutureExt;

#[tokio::test]
async fn every_accounts_reviews_of_one_pr_take_turns() {
    let memories = ForgeMemories::default();
    let key = "https://gitlab.example/g/r/-/merge_requests/1";
    let (user, review) = (memories.of("user a"), memories.of("review a"));

    let _submitting = user.turns().take(key.into()).await;

    let waiting = review.turns().take(key.into()).now_or_never();
    assert!(waiting.is_none(), "the review account submitted at once");
}
