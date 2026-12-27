use super::*;
use crate::facts::FactChange;
use crate::records::What;
use crate::stand_in::{Fixture, path, space};

fn changes(count: usize) -> Vec<NewChange> {
    (0..count)
        .map(|number| NewChange {
            watch: None,
            path: path("s3"),
            heard: Heard {
                identity: space("three"),
                selector: "s3".parse().unwrap(),
                name: None,
                what: What::Fact(FactChange {
                    fact: format!("fact {number}"),
                    from: None,
                    to: Some("set".into()),
                }),
                at: UnixTime::from_seconds(1),
            },
        })
        .collect()
}

async fn waiting(fixture: &Fixture, count: usize) {
    let owner = fixture.owner.clone();
    (fixture.watches.store)
        .write(move |tx| {
            append(tx, &owner, changes(count));
            Ok(())
        })
        .await
        .unwrap();
}

fn delivery(fixture: &Fixture) -> StoredDelivery {
    records::delivery(&fixture.watches.store.state(), &fixture.owner)
}

fn numbers(fixture: &Fixture) -> Vec<i64> {
    let state = fixture.watches.store.state();
    (records::changes_of(&state, &fixture.owner).iter())
        .map(|change| change.number)
        .collect()
}

#[tokio::test]
async fn the_oldest_changes_go_once_too_many_wait() {
    let fixture = Fixture::new().await;
    waiting(&fixture, MAX_WAITING + 3).await;
    assert_eq!(numbers(&fixture)[0], 4);
    assert_eq!(numbers(&fixture).len(), MAX_WAITING);
    assert_eq!(delivery(&fixture).dropped, 3);
    fixture.look().await;
    assert!(
        fixture.unread()[0].contains("3 older changes were left out"),
        "{:?}",
        fixture.unread()
    );
    assert_eq!(delivery(&fixture).dropped, 0);
}

#[tokio::test]
async fn changes_an_alert_tells_of_stay_until_it_is_read() {
    let fixture = Fixture::new().await;
    waiting(&fixture, 2).await;
    fixture.look().await;
    waiting(&fixture, MAX_WAITING + 1).await;
    assert_eq!(numbers(&fixture)[..3], [1, 2, 4]);
    fixture.read().await;
    fixture.look().await;
    assert_eq!(numbers(&fixture)[0], 4);
}

#[tokio::test]
async fn a_space_that_takes_no_alert_keeps_its_changes() {
    let fixture = Fixture::new().await;
    waiting(&fixture, 1).await;
    fixture.deafen(true);
    fixture.look().await;
    assert_eq!(numbers(&fixture), [1]);
    assert_eq!(delivery(&fixture).alert, None);
}

#[tokio::test]
async fn what_the_user_is_told_is_delivered() {
    let mut fixture = Fixture::new().await;
    fixture.owner = SpaceId::root();
    waiting(&fixture, 1).await;
    fixture.look().await;
    assert_eq!(numbers(&fixture), [0; 0]);
    assert_eq!(delivery(&fixture).alert, None);
}

#[tokio::test]
async fn a_completion_settles_what_was_read_and_takes_back_the_rest() {
    let fixture = Fixture::new().await;
    waiting(&fixture, 1).await;
    fixture.look().await;
    fixture.read().await;
    fixture.done(1).await;
    assert_eq!(numbers(&fixture), [0; 0], "it was read");

    fixture.undo();
    waiting(&fixture, 1).await;
    fixture.look().await;
    fixture.done(2).await;
    assert_eq!(numbers(&fixture), [2], "it was not");
    assert_eq!(delivery(&fixture).alert, None);
}
