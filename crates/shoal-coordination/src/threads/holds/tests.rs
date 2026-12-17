use shoal_protocol::reviews::ReviewId;

use shoal_ids::space_ids::SpaceId;

use super::{Keeper, StoredThreadHold};
use crate::threads::tests::{caller, open, tree};
use crate::time::UnixTime;

/// The holds of the migration sample: each finding's review's, then the
/// user's, a space's here and one of another machine.
pub(super) fn records() -> Vec<StoredThreadHold> {
    let hold = |thread_id, keeper, reason: Option<&str>, created_at| StoredThreadHold {
        thread_id,
        keeper,
        reason: reason.map(str::to_owned),
        created_at: UnixTime::from_seconds(created_at),
    };
    let review = |review: i64, workspace: &str| Keeper::Review {
        review_id: ReviewId(review),
        workspace_id: workspace.into(),
    };
    vec![
        hold(1, review(4, "work"), None, 1795721037),
        hold(1, Keeper::User, Some("Keep the design note"), 1795721100),
        hold(2, review(5, "own"), None, 1795721037),
        hold(
            2,
            Keeper::Space {
                space_id: "lead".into(),
            },
            None,
            1795721100,
        ),
        hold(
            2,
            Keeper::Elsewhere {
                space_id: "away".into(),
            },
            None,
            1795721160,
        ),
    ]
}

#[tokio::test]
async fn a_space_of_another_machine_holds_a_thread_without_a_record_here() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let id = thread.id;
    (fixture.store())
        .write(move |tx| {
            let keeper = Keeper::party(&tx.state(), &SpaceId::from("away"));
            super::place(tx, id, keeper, None);
            Ok(())
        })
        .await
        .unwrap();
    let held = (fixture.store())
        .read(move |db| {
            let holds = super::of_thread(db.state(), id);
            Ok(holds
                .into_iter()
                .map(|hold| hold.keeper.clone())
                .collect::<Vec<_>>())
        })
        .await
        .unwrap();
    let away = Keeper::Elsewhere {
        space_id: "away".into(),
    };
    assert_eq!(held, [away]);
}
