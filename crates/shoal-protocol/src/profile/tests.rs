use std::time::Duration;

use super::*;

#[tokio::test]
async fn a_unit_tallies_the_steps_its_task_takes() {
    let work = async {
        step(Kind::StoreRun, Duration::from_millis(2), || {
            Source::Named("read")
        });
        step(Kind::HubCall, Duration::from_millis(3), || {
            Source::Named("serve")
        });
    };

    let ((), tally) = within(&None, work).await;

    assert_eq!(tally.total(Kind::StoreRun), Duration::from_millis(2));
    assert_eq!(tally.total(Kind::HubCall), Duration::from_millis(3));
}

#[tokio::test]
async fn a_spawned_task_works_for_no_unit() {
    let work = async {
        tokio::spawn(async {
            step(Kind::StoreRun, Duration::from_millis(2), || {
                Source::Named("read")
            });
        })
        .await
        .unwrap();
    };

    let ((), tally) = within(&None, work).await;

    assert_eq!(tally.total(Kind::StoreRun), Duration::ZERO);
}

#[tokio::test]
async fn a_step_outside_a_unit_is_dropped() {
    step(Kind::StoreRun, Duration::from_millis(2), || {
        panic!("no unit names it")
    });
}
