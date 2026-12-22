use super::*;

pub(super) fn passing_on() -> Vec<PassingOn> {
    vec![PassingOn {
        space_id: SpaceId::from("space-0"),
        move_id: "move-0".into(),
    }]
}

#[tokio::test]
async fn the_end_of_an_earlier_moves_work_leaves_a_later_moves() {
    let manager = crate::stand_in::Fixture::new().await;
    let space = SpaceId::from("moved");
    let (earlier, later) = (manager.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            let earlier = record(tx, &space);
            let later = record(tx, &space);
            end(tx, &earlier);
            Ok((earlier, later))
        })
        .await
        .unwrap();

    assert_ne!(earlier, later);
    assert_eq!(all(&manager.store.state()), std::slice::from_ref(&later));
    (manager.store)
        .write(move |tx| {
            end(tx, &later);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(all(&manager.store.state()), []);
}
