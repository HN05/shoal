use std::time::{Duration, Instant};

use shoal_ids::repository_ids::RepositoryId;

use super::Absences;

#[test]
fn a_queue_is_alone_from_the_first_round_that_hears_of_no_other_driver() {
    let (absences, repository) = (Absences::default(), RepositoryId::from("r1"));
    let start = Instant::now();
    let minute = Duration::from_secs(60);

    assert_eq!(
        absences.alone_for(&repository, false, start),
        Duration::ZERO
    );
    assert_eq!(
        absences.alone_for(&repository, false, start + minute),
        minute
    );
    assert_eq!(
        absences.alone_for(&repository, true, start + 2 * minute),
        Duration::ZERO
    );
    assert_eq!(
        absences.alone_for(&repository, false, start + 3 * minute),
        Duration::ZERO
    );
    assert_eq!(
        absences.alone_for(&repository, false, start + 4 * minute),
        minute
    );
}

#[test]
fn each_repository_is_alone_on_its_own() {
    let absences = Absences::default();
    let (one, other) = (RepositoryId::from("r1"), RepositoryId::from("r2"));
    let start = Instant::now();
    let minute = Duration::from_secs(60);

    absences.alone_for(&one, false, start);
    assert_eq!(
        absences.alone_for(&other, false, start + minute),
        Duration::ZERO
    );
    assert_eq!(absences.alone_for(&one, false, start + minute), minute);
}
