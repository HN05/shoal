use super::*;

fn left_out(cache_dirs: &[&str], large_files: &[&str]) -> LeftOut {
    let owned = |paths: &[&str]| paths.iter().map(|path| (*path).to_owned()).collect();
    LeftOut {
        cache_dirs: owned(cache_dirs),
        large_files: owned(large_files),
    }
}

#[test]
fn each_path_left_out_is_told_once_until_it_stops_being_left_out() {
    let told = ToldLeftOut::default();
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    let untold = |space: &SpaceId, left_out: LeftOut| told.untold(space, left_out, |_| true);

    let first = untold(&space, left_out(&["target-opt1"], &[]));
    assert_eq!(first, left_out(&["target-opt1"], &[]));
    let again = untold(&space, left_out(&["target-opt1"], &["dump.bin"]));
    assert_eq!(again, left_out(&[], &["dump.bin"]));
    let other_space = untold(&other, left_out(&["target-opt1"], &[]));
    assert_eq!(other_space, left_out(&["target-opt1"], &[]));

    assert!(untold(&space, LeftOut::default()).is_empty());
    let back = untold(&space, left_out(&["target-opt1"], &[]));
    assert_eq!(back, left_out(&["target-opt1"], &[]));
}

#[test]
fn what_was_told_in_a_space_that_is_gone_is_forgotten() {
    let told = ToldLeftOut::default();
    let (gone, space) = (SpaceId::from("gone"), SpaceId::from("space"));
    told.untold(&gone, left_out(&["target-opt1"], &[]), |_| true);

    told.untold(&space, LeftOut::default(), |id| *id != gone);

    let entries = told.0.lock().unwrap();
    assert!(
        entries.is_empty(),
        "{:?}",
        entries.keys().collect::<Vec<_>>()
    );
}
