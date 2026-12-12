use std::time::Duration;

use shoal_protocol::placement::snapshot::SeedDelay;

use super::seed_delay;
use crate::{daemon::SeedProgress, time::UnixTime};

const BUILD: Duration = Duration::from_secs(600);

fn now() -> UnixTime {
    UnixTime::from_seconds(10_000)
}

fn seconds(seconds: u64) -> Option<SeedDelay> {
    Some(SeedDelay::new(Duration::from_secs(seconds)))
}

#[test]
fn a_current_seed_keeps_nothing_waiting_whatever_its_builds_take() {
    assert_eq!(
        seed_delay(Some(SeedProgress::Current), None, now()),
        seconds(0)
    );
}

#[test]
fn a_seed_behind_keeps_work_waiting_for_a_whole_build() {
    let behind = Some(SeedProgress::Behind);
    assert_eq!(seed_delay(behind, Some(BUILD), now()), seconds(600));
    assert_eq!(seed_delay(behind, None, now()), None);
}

#[test]
fn a_building_seed_keeps_work_waiting_for_the_rest_of_its_build() {
    let since = now() - Duration::from_secs(450);
    let building = Some(SeedProgress::Building { since });
    assert_eq!(seed_delay(building, Some(BUILD), now()), seconds(150));
    let overdue = Some(SeedProgress::Building {
        since: now() - Duration::from_secs(900),
    });
    assert_eq!(seed_delay(overdue, Some(BUILD), now()), seconds(0));
    assert_eq!(seed_delay(building, None, now()), None);
}

#[test]
fn a_machine_cannot_tell_the_delay_of_a_missing_or_failed_seed() {
    assert_eq!(seed_delay(None, Some(BUILD), now()), None);
    let failed = Some(SeedProgress::Failed);
    assert_eq!(seed_delay(failed, Some(BUILD), now()), None);
}
