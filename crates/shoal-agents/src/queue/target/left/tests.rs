use super::*;

#[test]
fn a_shorter_profile_holds_its_last_value_against_a_longer_one() {
    let mut left = Left::flat(10);
    left.sub(&Profile::new(vec![4, 2], 1));
    left.add(&Profile::new(vec![0, 0, 0, 3], 0));
    assert_eq!(
        left,
        Left {
            steps: vec![6, 8, 9, 12],
            after: 9
        }
    );
    assert_eq!(left.least(), 6);
}

#[test]
fn an_overrun_lasts_its_whole_steps() {
    let overrun = Overrun::of(5, Duration::from_secs(35));
    assert_eq!(overrun, Overrun { bytes: 5, steps: 3 });
}
