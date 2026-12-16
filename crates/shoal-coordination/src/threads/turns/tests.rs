use super::*;
use crate::{item_numbers::ItemNumber, stand_in::Fixture, test_support};
use shoal_store::{kinds::Kind, test_support::seeds, watches::Changes};

#[tokio::test]
async fn the_last_post_and_its_removal_wake_only_their_thread() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = fixture.store();
    let id = store
        .write(|tx| {
            let opener = SpaceId::from("opener");
            seeds::bare_space(tx, &opener)?;
            let number = |item| ItemNumber {
                space: 1.into(),
                item,
            };
            test_support::waiting_thread(tx, &opener, &"another".into(), number(1))?;
            test_support::waiting_thread(tx, &opener, &"away".into(), number(2))
        })
        .await?;
    assert_eq!(involving(&store.state(), &"away".into()), [id]);
    let mut watch = store.watch_records(interests());
    let expected = || Changes::Keys([(ThreadNumberKind::NAME, thread_numbers::key(id))].into());
    let post = store
        .write(move |tx| {
            let post = records::seed_post(tx, id, &"opener".into())?;
            let mut answer = stored::post(&tx.state(), post)?;
            answer.side = Some(shoal_protocol::threads::Side::Holder);
            stored::put_post(tx, answer);
            Ok(post)
        })
        .await?;
    assert_eq!(watch.drain(), Some(expected()));
    store
        .write(move |tx| {
            assert!(waiting(&tx.read(), Some(&[id].into()))?.is_empty());
            assert!(stored::remove_post(tx, post));
            Ok(())
        })
        .await?;
    assert_eq!(watch.drain(), Some(expected()));
    store
        .read(move |read| {
            let selected = waiting(read, Some(&[id].into()))?;
            let full: Vec<_> = records::open_with_posts(read)?
                .into_iter()
                .filter(|t| t.is_waiting() && t.id == id)
                .collect();
            assert_eq!(selected, full);
            assert_eq!(selected.len(), 1);
            Ok(())
        })
        .await
}
