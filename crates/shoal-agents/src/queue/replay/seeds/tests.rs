use super::*;

fn at(minutes: u64) -> UnixTime {
    UnixTime::from_seconds(1_000_000) + Duration::from_secs(minutes * 60)
}

fn minutes(minutes: u64) -> Option<SeedDelay> {
    Some(SeedDelay::new(Duration::from_secs(minutes * 60)))
}

#[test]
fn requests_within_the_spread_of_a_move_are_that_move() {
    let requests = vec![at(10), at(0), at(1), at(30), at(31)];

    assert_eq!(moves(requests), vec![at(0), at(10), at(30)]);
}

#[test]
fn a_seed_falls_behind_when_the_branch_moves_and_catches_up_once_its_build_ends() {
    let built = [SeedRun::ended(at(0), at(10))];
    let moves = [at(20)];

    assert_eq!(seed_delay(&built, &moves, at(15)), minutes(0));
    assert_eq!(seed_delay(&built, &moves, at(25)), minutes(10));
    let building = [built[0], SeedRun::building(at(26))];
    assert_eq!(seed_delay(&building, &moves, at(30)), minutes(6));
    let caught_up = [built[0], SeedRun::ended(at(26), at(36))];
    assert_eq!(seed_delay(&caught_up, &moves, at(40)), minutes(0));
}

#[test]
fn a_run_that_ends_later_still_builds_at_an_earlier_moment() {
    let runs = [
        SeedRun::ended(at(0), at(10)),
        SeedRun::ended(at(30), at(50)),
    ];

    assert_eq!(seed_delay(&runs, &[at(25)], at(35)), minutes(5));
}

#[test]
fn a_seed_without_a_build_before_now_tells_no_delay() {
    let runs = [SeedRun::ended(at(30), at(40))];

    assert_eq!(seed_delay(&runs, &[], at(20)), None);
    assert_eq!(seed_delay(&[], &[at(0)], at(20)), None);
}
