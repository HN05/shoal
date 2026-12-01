use rusqlite::OptionalExtension as _;
use shoal_ids::space_ids::SpaceNumber;

use super::{forget_space, number_space};
use crate::stand_in::Fixture;
use crate::threads::tests::{caller, open, tree};

/// The number of the space the thread `id` is numbered in, `Some(None)`
/// while it is unnumbered, or `None` once it is gone.
async fn space_number(fixture: &Fixture, id: i64) -> Option<Option<u32>> {
    fixture
        .store()
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT space_number FROM threads WHERE id=?1",
                    [id],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_space_s_threads_follow_its_number_and_lose_it_with_none() {
    let tree = tree().await;
    let thread = open(&tree.fixture, Some(&caller(&tree.child)), None).await;
    for (number, numbered) in [(40, Some(40)), (0, None)] {
        let space = tree.child.id.clone();
        tree.fixture
            .store()
            .write(move |tx| number_space(tx, &space, SpaceNumber::new(number)))
            .await
            .unwrap();
        assert_eq!(space_number(&tree.fixture, thread.id).await, Some(numbered));
    }
}

#[tokio::test]
async fn forgetting_a_space_deletes_its_threads_alone() {
    let tree = tree().await;
    let forgotten = open(&tree.fixture, Some(&caller(&tree.child)), None).await;
    let kept = open(&tree.fixture, Some(&caller(&tree.sibling)), None).await;
    let space = tree.child.id.clone();
    tree.fixture
        .store()
        .write(move |tx| forget_space(tx, &space))
        .await
        .unwrap();
    assert_eq!(space_number(&tree.fixture, forgotten.id).await, None);
    assert!(space_number(&tree.fixture, kept.id).await.is_some());
}
