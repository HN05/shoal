use super::*;

pub(super) fn highest() -> Vec<Highest> {
    vec![Highest { taken: 7, seen: 9 }]
}
use rusqlite::Connection;
use shoal_store::Write;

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

/// Keep `spares` as the hub gave them, with `taken` and `seen`.
fn numbered(tx: &Write<'_>, spares: &[i64], taken: i64, seen: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_alert_numbering(id, record) VALUES (1, ?1)",
        [Json::<NumberingRecord>::new(Highest { taken, seen })],
    )?;
    for spare in spares {
        tx.execute(
            "INSERT INTO hub_alert_numbering_spares(number) VALUES (?1)",
            [spare],
        )?;
    }
    Ok(())
}

fn unconfirmed(tx: &Connection) -> Result<Vec<i64>> {
    let mut statement = tx.prepare("SELECT number FROM hub_unconfirmed_alerts ORDER BY number")?;
    let numbers = statement.query_map([], |row| row.get(0))?;
    Ok(numbers.collect::<rusqlite::Result<_>>()?)
}

#[tokio::test]
async fn alerts_take_spares_in_order_then_wait_above_every_known_number() {
    let (_temp, store) = store().await;
    let (numbers, waiting) = store
        .write(|tx| {
            // Numbered alone, then by a hub whose spares one alert here
            // holds already.
            let alone = record(tx)?;
            numbered(tx, &[1, 9, 4], 0, 30)?;
            let numbers = [alone, record(tx)?, record(tx)?, record(tx)?];
            Ok((numbers, unconfirmed(tx)?))
        })
        .await
        .unwrap();
    // Past its spares, a machine numbers above the highest another
    // machine's alert took, which waits for the hub.
    assert_eq!(numbers, [1, 4, 9, 31]);
    assert_eq!(waiting, [31]);
}

#[tokio::test]
async fn a_number_taken_once_is_never_taken_again_here() {
    let (_temp, store) = store().await;
    let numbers = store
        .write(|tx| {
            numbered(tx, &[5, 6], 0, 0)?;
            let first = record(tx)?;
            tx.execute("DELETE FROM alerts WHERE id=?1", [first])?;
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
            Ok([renumber(tx, first, second)?, renumber(tx, first, 7)?])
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
            numbered(tx, &[3, 2], 50, 0)?;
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
            tx.execute_batch(
                "INSERT INTO alerts(id,created_at,sender,recipient_id,read,record) VALUES
                    (1,10,'user','00000000-0000-0000-0000-000000000000',1,'{\"kind\":\"message\",\"message\":\"old\"}'),
                    (2,10,'user','00000000-0000-0000-0000-000000000000',0,'{\"kind\":\"message\",\"message\":\"unread\"}'),
                    (3,30,'user','00000000-0000-0000-0000-000000000000',1,'{\"kind\":\"message\",\"message\":\"new\"}');",
            )?;
            for number in [1, 2, 3] {
                displace(tx, number, UnixTime::from_seconds(20))?;
            }
            let mut statement = tx.prepare("SELECT id FROM alerts ORDER BY id")?;
            let left = statement.query_map([], |row| row.get(0))?;
            Ok(left.collect::<rusqlite::Result<Vec<i64>>>()?)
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
            numbered(tx, &[2, 3], 50, 0)?;
            let taken = [record(tx)?, record(tx)?];
            tx.execute("DELETE FROM alerts", [])?;
            Ok([taken[0], taken[1], record(tx)?])
        })
        .await
        .unwrap();
    assert_eq!(numbers, [2, 3, 51]);
}

fn spares(tx: &Connection) -> Result<Vec<i64>> {
    let mut statement =
        tx.prepare("SELECT number FROM hub_alert_numbering_spares ORDER BY number")?;
    let numbers = statement.query_map([], |row| row.get(0))?;
    Ok(numbers.collect::<rusqlite::Result<_>>()?)
}

#[tokio::test]
async fn kept_spares_replace_those_before_and_start_above_the_store_s_numbers() {
    let (_temp, store) = store().await;
    let (kept, number) = store
        .write(|tx| {
            // The store numbered two alerts before the hub, then one went.
            record(tx)?;
            let withdrawn = record(tx)?;
            tx.execute("DELETE FROM alerts WHERE id=?1", [withdrawn])?;
            keep_spares(tx, &[1, 9])?;
            keep_spares(tx, &[])?;
            Ok((spares(tx)?, record(tx)?))
        })
        .await
        .unwrap();
    assert!(kept.is_empty(), "{kept:?}");
    assert_eq!(number, 3);
}

#[tokio::test]
async fn numbers_wait_for_the_hub_until_confirmed_or_forgotten() {
    let (_temp, store) = store().await;
    let (waiting, confirmed, forgotten) = store
        .write(|tx| {
            keep_spares(tx, &[4])?;
            for number in [2, 3, 2] {
                await_confirmation(tx, number)?;
            }
            let waiting = unconfirmed(tx)?;
            confirm(tx, 2)?;
            let confirmed = unconfirmed(tx)?;
            forget(tx)?;
            Ok((
                waiting,
                confirmed,
                (unconfirmed(tx)?, spares(tx)?, next(tx)?),
            ))
        })
        .await
        .unwrap();
    assert_eq!(waiting, [2, 3]);
    assert_eq!(confirmed, [3]);
    assert_eq!(forgotten, (vec![], vec![], None));
}
