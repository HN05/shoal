use std::collections::BTreeMap;

use anyhow::Result;
use shoal_core::config::Config;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{CarriedParty, PartyState, ThreadChange};

use super::{heard, keep, take};
use crate::notices::{provisional, take_thread_change};
use crate::stand_in;

const REMOVED: ThreadChange = ThreadChange::Removed { completion: None };

fn party() -> SpaceId {
    SpaceId::from("party")
}

fn standing(state: PartyState, changed: bool) -> Option<BTreeMap<SpaceId, CarriedParty>> {
    Some(BTreeMap::from([(party(), CarriedParty { state, changed })]))
}

fn moved() -> SpaceId {
    SpaceId::from("moved")
}

/// The state the party's changes leave, which `through` they end at.
async fn state_after(changes: &[ThreadChange]) -> Result<(u64, PartyState)> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let changes = changes.to_vec();
    let heard = hub
        .store
        .write(move |tx| {
            for (number, change) in (1..).zip(changes) {
                assert!(take_thread_change(tx, &party(), number, change)?);
            }
            Ok(heard(&tx.state(), &party()))
        })
        .await?;
    Ok((heard.through, heard.state))
}

#[tokio::test]
async fn the_last_change_of_each_kind_tells_where_the_party_stands() -> Result<()> {
    use ThreadChange::{Completed, Restored, Undone};
    let finished = PartyState::Finished;
    let cases = [
        (vec![], (0, PartyState::Working)),
        (vec![Completed], (1, finished)),
        (vec![Completed, Undone], (2, PartyState::Working)),
        (vec![REMOVED], (1, PartyState::Removed { finished: false })),
        (
            vec![Completed, REMOVED],
            (2, PartyState::Removed { finished: true }),
        ),
        (vec![Completed, REMOVED, Restored], (3, finished)),
        (
            vec![REMOVED, Restored, Completed, REMOVED, Restored],
            (5, finished),
        ),
        (
            vec![Completed, REMOVED, Restored, Undone],
            (4, PartyState::Working),
        ),
    ];
    for (changes, expected) in cases {
        assert_eq!(state_after(&changes).await?, expected, "{changes:?}");
    }
    Ok(())
}

#[tokio::test]
async fn a_restore_takes_a_later_state_than_the_source_heard_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let (first, second) = hub
        .store
        .write(|tx| {
            let source = heard(&tx.state(), &party());
            keep(tx, &moved(), BTreeMap::from([(party(), source)]));
            take_thread_change(tx, &party(), 1, REMOVED)?;
            Ok((take(tx, &moved()), take(tx, &moved())))
        })
        .await?;
    let removed = PartyState::Removed { finished: false };
    assert_eq!(first, standing(removed, true));
    assert_eq!(second, None);
    Ok(())
}

/// A party removed and restored meanwhile stands where the source left it,
/// and so do threads that followed it.
#[tokio::test]
async fn a_party_back_where_the_source_heard_it_stands_unchanged() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let taken = hub
        .store
        .write(|tx| {
            let source = heard(&tx.state(), &party());
            keep(tx, &moved(), BTreeMap::from([(party(), source)]));
            take_thread_change(tx, &party(), 1, REMOVED)?;
            take_thread_change(tx, &party(), 2, ThreadChange::Restored)?;
            Ok(take(tx, &moved()))
        })
        .await?;
    assert_eq!(taken, standing(PartyState::Working, false));
    Ok(())
}

/// The importer catches up with the notices the source took by delivery.
#[tokio::test]
async fn a_party_stands_where_the_source_heard_it_later_than_this_machine() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let taken = hub
        .store
        .write(|tx| {
            let source = shoal_protocol::hub::notices::Heard {
                through: 2,
                state: PartyState::Removed { finished: false },
            };
            keep(tx, &moved(), BTreeMap::from([(party(), source)]));
            take_thread_change(tx, &party(), 1, ThreadChange::Completed)?;
            Ok(take(tx, &moved()))
        })
        .await?;
    let removed = PartyState::Removed { finished: false };
    assert_eq!(taken, standing(removed, false));
    Ok(())
}

#[tokio::test]
async fn an_arrival_without_parties_is_still_an_arrival_and_a_restore_none() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let (arrived, restored) = hub
        .store
        .write(|tx| {
            keep(tx, &moved(), BTreeMap::new());
            Ok((take(tx, &moved()), take(tx, &party())))
        })
        .await?;
    assert_eq!(arrived, Some(BTreeMap::new()));
    assert_eq!(restored, None);
    Ok(())
}

/// A removal the source heard, then a restore here that the hub has yet to
/// order, which comes after it.
#[tokio::test]
async fn a_restore_the_hub_has_yet_to_order_follows_a_removal_the_source_heard() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let taken = hub
        .store
        .write(|tx| {
            let removed = shoal_protocol::hub::notices::Heard {
                through: 3,
                state: PartyState::Removed { finished: false },
            };
            keep(tx, &moved(), BTreeMap::from([(party(), removed)]));
            provisional::record(tx, &party(), 1, ThreadChange::Restored);
            Ok(take(tx, &moved()))
        })
        .await?;
    assert_eq!(taken, standing(PartyState::Working, true));
    Ok(())
}

/// Removed, restored and finished here while the hub was out of reach,
/// after a source that heard it working.
#[tokio::test]
async fn changes_the_hub_has_yet_to_order_tell_where_a_party_stands() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let taken = hub
        .store
        .write(|tx| {
            let working = heard(&tx.state(), &party());
            keep(tx, &moved(), BTreeMap::from([(party(), working)]));
            provisional::record(tx, &party(), 1, REMOVED);
            provisional::record(tx, &party(), 2, ThreadChange::Restored);
            provisional::record(tx, &party(), 3, ThreadChange::Completed);
            Ok(take(tx, &moved()))
        })
        .await?;
    assert_eq!(taken, standing(PartyState::Finished, true));
    Ok(())
}

#[tokio::test]
async fn a_removal_the_hub_has_yet_to_order_follows_a_finish_the_source_heard() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let taken = hub
        .store
        .write(|tx| {
            let finished = shoal_protocol::hub::notices::Heard {
                through: 2,
                state: PartyState::Finished,
            };
            keep(tx, &moved(), BTreeMap::from([(party(), finished)]));
            provisional::record(tx, &party(), 1, REMOVED);
            Ok(take(tx, &moved()))
        })
        .await?;
    assert_eq!(
        taken,
        standing(PartyState::Removed { finished: true }, true)
    );
    Ok(())
}
