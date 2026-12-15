use shoal_ids::space_ids::SpaceId;
use shoal_selectors::{Kind, Position};

use super::*;

#[tokio::test]
async fn a_bare_review_number_names_a_review_of_the_chat_this_runs_in() {
    let home = tempfile::tempdir().unwrap();
    let env = [(crate::env::SPACE, "chat")].into_iter().collect();
    let ctx = Context::new(crate::paths::Paths::for_test(home.path()), env, true);
    let review = Position::of(&[Kind::Review]).parse("review1").unwrap();
    let numbered = numbered(&ctx, review, None).await.unwrap();
    let chat = SpaceSelector::id(&SpaceId::from("chat"));
    assert_eq!((numbered.workspace, numbered.number), (chat, 1));
}
