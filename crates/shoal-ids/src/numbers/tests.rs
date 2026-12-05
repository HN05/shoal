use super::*;
use crate::repository_ids::RepositoryNumber;

#[test]
fn the_smallest_free_number_fills_the_first_gap_or_follows_the_highest() {
    assert_eq!(smallest_free([]), 1);
    assert_eq!(smallest_free([3, 1, 4, 1]), 2);
    assert_eq!(smallest_free([2, 1, 3]), 4);
    // Zero counts no number of the sequence.
    assert_eq!(smallest_free([0, 2]), 1);
}

#[test]
fn a_kind_of_number_takes_the_smallest_free_one_of_its_own_kind() {
    let held = [1, 2, 4].map(RepositoryNumber::new);
    assert_eq!(
        RepositoryNumber::smallest_free(held),
        RepositoryNumber::new(3)
    );
}
