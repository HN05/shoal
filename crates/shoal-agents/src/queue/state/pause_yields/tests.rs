use super::*;

const GIB: u64 = 1 << 30;

fn counted(yields: PauseYields, freed: &[u64], at: Instant) -> PauseYields {
    (freed.iter()).fold(yields, |yields, freed| yields.count(8 * GIB, *freed, at))
}

#[test]
fn pauses_that_free_too_little_on_average_stop_further_pauses() {
    let now = Instant::now();
    let yields = counted(PauseYields::default(), &[GIB, GIB, 2 * GIB], now);

    assert!(!yields.free_enough(now), "{yields:?}");
}

#[test]
fn too_few_pauses_judge_nothing() {
    let now = Instant::now();
    let yields = counted(PauseYields::default(), &[0, 0], now);

    assert!(yields.free_enough(now), "{yields:?}");
}

#[test]
fn a_pause_that_frees_enough_lifts_the_share_back_over_half() {
    let now = Instant::now();
    let yields = counted(PauseYields::default(), &[3 * GIB, 3 * GIB, 3 * GIB], now);
    assert!(!yields.free_enough(now), "{yields:?}");

    let yields = counted(yields, &[8 * GIB, 8 * GIB], now);

    assert!(yields.free_enough(now), "{yields:?}");
}

#[test]
fn a_machine_tries_pauses_again_once_its_last_pause_is_old() {
    let now = Instant::now();
    let yields = counted(PauseYields::default(), &[0, 0, 0], now);

    assert!(!yields.free_enough(now + STANDS_FOR - Duration::from_secs(1)));
    assert!(yields.free_enough(now + STANDS_FOR));
}
