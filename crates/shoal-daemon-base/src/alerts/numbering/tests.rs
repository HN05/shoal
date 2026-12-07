use super::*;

pub(super) fn numberings() -> Vec<Numbering> {
    vec![Numbering {
        taken: 7,
        seen: 9,
        spares: vec![10, 12],
    }]
}

pub(super) fn unconfirmed() -> Vec<Unconfirmed> {
    vec![Unconfirmed { number: 8 }]
}

use shoal_ids::space_ids::SpaceId;

use crate::alerts::{About, AlertKind, NewAlert, insert};

/// A store in a temporary state directory.
async fn store() -> (tempfile::TempDir, crate::store::Store) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
        .await
        .unwrap();
    (temp, store)
}

/// Record an alert for the user, returning its number.
fn record(tx: &Write<'_>) -> Result<i64> {
    let alert = NewAlert::shoal(AlertKind::Message, About::default(), "hello".into());
    insert(tx, None, &alert, false, false)
}

fn waiting(tx: &Write<'_>) -> Vec<i64> {
    super::unconfirmed(&tx.state())
}

/// The alerts left.
fn left(tx: &Write<'_>) -> Vec<i64> {
    let state = tx.state();
    record::every(&state).iter().map(|kept| kept.id).collect()
}

#[tokio::test]
async fn alerts_take_spares_in_order_then_wait_above_every_known_number() {
    let (_temp, store) = store().await;
    let (numbers, pending) = store
        .write(|tx| {
            // Numbered alone, then by a hub whose spares one alert here
            // holds already.
            let alone = record(tx)?;
            seed(tx, 0, 30, &[1, 9, 4]);
            let numbers = [alone, record(tx)?, record(tx)?, record(tx)?];
            Ok((numbers, waiting(tx)))
        })
        .await
        .unwrap();
    // Past its spares, a machine numbers above the highest another
    // machine's alert took, which waits for the hub.
    assert_eq!(numbers, [1, 4, 9, 31]);
    assert_eq!(pending, [31]);
}

#[tokio::test]
async fn a_number_taken_once_is_never_taken_again_here() {
    let (_temp, store) = store().await;
    let numbers = store
        .write(|tx| {
            seed(tx, 0, 0, &[5, 6]);
            let first = record(tx)?;
            record::delete(tx, [first]);
            Ok([first, record(tx)?])
        })
        .await
        .unwrap();
    assert_eq!(numbers, [5, 6]);
}

#[tokio::test]
async fn renumbering_gives_way_to_an_alert_that_holds_the_number() {
    let (_temp, store) = store().await;
    let renumbered = store
        .write(|tx| {
            let (first, second) = (record(tx)?, record(tx)?);
            Ok([renumber(tx, first, second), renumber(tx, first, 7)])
        })
        .await
        .unwrap();
    assert_eq!(renumbered, [false, true]);
}

#[tokio::test]
async fn a_spare_below_the_numbers_taken_is_taken_in_turn() {
    let (_temp, store) = store().await;
    let numbers = store
        .write(|tx| {
            seed(tx, 50, 0, &[3, 2]);
            Ok([record(tx)?, record(tx)?])
        })
        .await
        .unwrap();
    assert_eq!(numbers, [2, 3]);
}

#[tokio::test]
async fn only_a_read_alert_recorded_before_gives_its_number_up() {
    let (_temp, store) = store().await;
    let left = store
        .write(|tx| {
            let at = |id, seconds, message| {
                record::Kept::seeded(id, SpaceId::ROOT, message)
                    .recorded_at(UnixTime::from_seconds(seconds))
            };
            at(1, 10, "old").marked_read().seed(tx);
            at(2, 10, "unread").seed(tx);
            at(3, 30, "new").marked_read().seed(tx);
            for number in [1, 2, 3] {
                displace(tx, number, UnixTime::from_seconds(20));
            }
            Ok(left(tx))
        })
        .await
        .unwrap();
    assert_eq!(left, [2, 3]);
}

#[tokio::test]
async fn a_number_taken_offline_passes_every_number_taken_before_lower_spares() {
    let (_temp, store) = store().await;
    let numbers = store
        .write(|tx| {
            seed(tx, 50, 0, &[2, 3]);
            let taken = [record(tx)?, record(tx)?];
            record::delete(tx, taken);
            Ok([taken[0], taken[1], record(tx)?])
        })
        .await
        .unwrap();
    assert_eq!(numbers, [2, 3, 51]);
}

#[tokio::test]
async fn kept_spares_replace_those_before_and_start_above_the_store_s_numbers() {
    let (_temp, store) = store().await;
    let (kept, number) = store
        .write(|tx| {
            // The store numbered two alerts before the hub, then one went.
            record(tx)?;
            let withdrawn = record(tx)?;
            record::delete(tx, [withdrawn]);
            keep_spares(tx, &[1, 9]);
            keep_spares(tx, &[]);
            Ok((spares(&tx.state()), record(tx)?))
        })
        .await
        .unwrap();
    assert!(kept.is_empty(), "{kept:?}");
    assert_eq!(number, 3);
}

#[tokio::test]
async fn numbers_wait_for_the_hub_until_confirmed_or_forgotten() {
    let (_temp, store) = store().await;
    let (before, confirmed, forgotten) = store
        .write(|tx| {
            keep_spares(tx, &[4]);
            for number in [2, 3, 2] {
                await_confirmation(tx, number);
            }
            let before = waiting(tx);
            confirm(tx, 2);
            let confirmed = waiting(tx);
            forget(tx);
            Ok((
                before,
                confirmed,
                (waiting(tx), spares(&tx.state()), next(tx)?),
            ))
        })
        .await
        .unwrap();
    assert_eq!(before, [2, 3]);
    assert_eq!(confirmed, [3]);
    assert_eq!(forgotten, (vec![], vec![], None));
}
