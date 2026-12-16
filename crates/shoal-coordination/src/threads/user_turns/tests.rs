use super::*;
use crate::stand_in::Fixture;
use crate::{item_numbers, threads};
use anyhow::Result;
use shoal_store::test_support::seeds;

#[tokio::test]
async fn posts_moves_and_removals_reach_the_spaces_that_show_the_question() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = fixture.store();
    let (thread, number) = store
        .write(|tx| {
            let owner = SpaceId::from("first");
            seeds::bare_space(tx, &owner)?;
            seeds::bare_space(tx, &"next".into())?;
            let number = item_numbers::next(&tx.read(), &owner)?;
            Ok((threads::seed(tx, &owner, &SpaceId::root(), number)?, number))
        })
        .await?;
    let mut first = store.watch_records(user_turn_interests(&"first".into()));
    let mut next = store.watch_records(user_turn_interests(&"next".into()));
    let post = store
        .write(move |tx| threads::seed_post(tx, thread, &"first".into()))
        .await?;
    assert!(first.drain().is_some());
    assert_eq!(next.drain(), None);

    store
        .write(move |tx| threads::give_to(tx, number, &"next".into()))
        .await?;
    assert!(first.drain().is_some());
    assert!(next.drain().is_some());

    store
        .write(move |tx| Ok(stored::remove_post(tx, post)))
        .await?;
    assert_eq!(first.drain(), None);
    assert!(next.drain().is_some());
    store
        .write(move |tx| threads::delete_threads(tx, &[thread]))
        .await?;
    assert!(next.drain().is_some());
    Ok(())
}

#[tokio::test]
async fn a_party_number_matters_only_without_a_canonical_number() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = fixture.store();
    let thread = store
        .write(|tx| {
            let owner = SpaceId::from("owner");
            seeds::bare_space(tx, &owner)?;
            seeds::bare_space(tx, &"party".into())?;
            let number = item_numbers::next(&tx.read(), &owner)?;
            threads::seed(tx, &owner, &SpaceId::root(), number)
        })
        .await?;
    let mut watch = store.watch_records(user_turn_interests(&"owner".into()));
    store
        .write(move |tx| party_numbers::join(tx, thread, &"party".into()))
        .await?;
    assert_eq!(watch.drain(), None);
    store
        .write(|tx| threads::number_space(tx, &"owner".into(), 0.into()))
        .await?;
    assert!(watch.drain().is_some());
    store
        .write(|tx| seeds::forget_space(tx, &"party".into()))
        .await?;
    assert!(watch.drain().is_some());
    Ok(())
}
