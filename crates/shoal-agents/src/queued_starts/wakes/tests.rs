use std::collections::HashSet;
use std::future::pending;
use std::pin::pin;
use std::time::Duration;

use anyhow::Result;
use futures_util::poll;
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::Kind;
use shoal_store::space_records::SpaceKind;
use shoal_store::test_support::seeds;
use shoal_store::watches::{Changes, Interest};
use shoal_store::{Key, Store};
use tokio::sync::{Notify, watch};
use tokio::time::advance;

use super::{SWEEP_INTERVAL, Wakes, Work};
use crate::stand_in::Fixture;

const ADMITTED: &str = "admitted";
const PREPARED: &str = "prepared";

/// Admission watching one space and preparations another, standing in for
/// their real inputs.
fn wakes(store: &Store) -> (Wakes<()>, watch::Sender<()>, watch::Sender<Option<u64>>) {
    let admission = store.watch_records([Interest::one::<SpaceKind>(Key::new(ADMITTED))]);
    let preparations = store.watch_records([Interest::one::<SpaceKind>(Key::new(PREPARED))]);
    let (config, config_changes) = watch::channel(());
    let (recovered, recoveries) = watch::channel(None);
    let wakes = Wakes::new((admission, preparations), config_changes, recoveries);
    (wakes, config, recovered)
}

async fn put_space(store: &Store, id: &str) -> Result<()> {
    let id = SpaceId::from(id);
    store.write(move |tx| seeds::bare_space(tx, &id)).await
}

#[tokio::test(start_paused = true)]
async fn changes_during_a_pass_combine_into_one_next_pass() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = &fixture.agents.store;
    let (mut wakes, _config, _recovered) = wakes(store);
    put_space(store, PREPARED).await?;
    put_space(store, ADMITTED).await?;

    let work = wakes.next(pending()).await;

    let expected = Work {
        admission: true,
        preparations: Some(Changes::Keys(keys(&[PREPARED]))),
    };
    assert_eq!(work, expected);
    let mut next = pin!(wakes.next(pending()));
    assert!(poll!(next.as_mut()).is_pending());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_unrelated_commit_wakes_nothing() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = &fixture.agents.store;
    let (mut wakes, _config, _recovered) = wakes(store);
    let mut next = pin!(wakes.next(pending()));

    put_space(store, "elsewhere").await?;

    assert!(poll!(next.as_mut()).is_pending());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_preparation_change_leaves_admission_out() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = &fixture.agents.store;
    let (mut wakes, _config, _recovered) = wakes(store);
    put_space(store, PREPARED).await?;

    let work = wakes.next(pending()).await;

    assert_eq!(work, Work::preparations(Changes::Keys(keys(&[PREPARED]))));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_queue_wake_during_a_pass_reruns_everything() -> Result<()> {
    let fixture = Fixture::new().await;
    let (mut wakes, _config, _recovered) = wakes(&fixture.agents.store);
    let woken = Notify::new();
    woken.notify_one();

    let work = wakes.next(woken.notified()).await;

    assert_eq!(work, Work::everything());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_reload_or_recovery_reruns_everything() -> Result<()> {
    let fixture = Fixture::new().await;
    let (mut wakes, config, recovered) = wakes(&fixture.agents.store);

    config.send_replace(());
    assert_eq!(wakes.next(pending()).await, Work::everything());
    recovered.send_replace(Some(1));
    assert_eq!(wakes.next(pending()).await, Work::everything());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn the_sweep_reruns_everything_while_only_preparations_change() -> Result<()> {
    let fixture = Fixture::new().await;
    let store = &fixture.agents.store;
    let (mut wakes, _config, _recovered) = wakes(store);
    let started = tokio::time::Instant::now();
    let early = SWEEP_INTERVAL - Duration::from_secs(1);

    advance(early).await;
    put_space(store, PREPARED).await?;
    assert!(!wakes.next(pending()).await.admission);

    assert_eq!(wakes.next(pending()).await, Work::everything());
    assert_eq!(started.elapsed(), SWEEP_INTERVAL);
    Ok(())
}

fn keys(ids: &[&str]) -> HashSet<(&'static str, Key)> {
    (ids.iter())
        .map(|id| (SpaceKind::NAME, Key::from(*id)))
        .collect()
}
