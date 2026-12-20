use std::collections::HashSet;
use std::time::Duration;

use shoal_store::Key;

use super::*;

fn changed(launches: &[&str]) -> Option<Changes> {
    let keys = launches
        .iter()
        .map(|launch| ("demo_starts", Key::new(*launch)));
    Some(Changes::Keys(keys.collect::<HashSet<_>>()))
}

fn launches(work: &Work) -> Vec<String> {
    work.launches.iter().cloned().collect()
}

#[test]
fn changes_during_a_pass_add_up_for_the_next_one() {
    let mut work = Work::default();
    assert!(work.is_empty());
    work.add_changes(changed(&["first"]));
    work.add_changes(None);
    work.add_changes(changed(&["second", "first"]));
    work.add_launches(["due".to_owned()]);
    assert_eq!(launches(&work), ["due", "first", "second"]);
    assert!(!work.every_start);
}

#[test]
fn lost_changes_check_every_start() {
    let mut work = Work::default();
    work.add_changes(changed(&["first"]));
    work.add_changes(Some(Changes::Rebuild));
    assert!(work.every_start);
}

#[test]
fn deadlines_keep_starts_a_pass_left_unchecked() {
    let now = UnixTime::now();
    let mut deadlines = Deadlines::default();
    let mut work = Work::every_start();
    let soon = now + Duration::from_secs(5);
    let later = now + Duration::from_secs(60);
    let checked = vec![
        ("waiting".to_owned(), Some(later)),
        ("other".to_owned(), Some(soon)),
    ];
    deadlines.record(&work, checked);
    work = Work::default();
    work.add_launches(["moved".to_owned()]);
    deadlines.record(&work, vec![("moved".to_owned(), None)]);
    assert_eq!(deadlines.next(), Some(soon));
    assert!(deadlines.take_due(now).is_empty());
    assert_eq!(deadlines.take_due(soon), ["other"]);
    assert_eq!(deadlines.next(), Some(later));
}

#[test]
fn a_pass_of_every_start_drops_the_deadlines_of_starts_that_went() {
    let now = UnixTime::now();
    let mut deadlines = Deadlines::default();
    deadlines.record(&Work::default(), vec![("gone".to_owned(), Some(now))]);
    let kept = now + Duration::from_secs(1);
    deadlines.record(&Work::every_start(), vec![("kept".to_owned(), Some(kept))]);
    assert_eq!(deadlines.take_due(kept), ["kept"]);
    assert_eq!(deadlines.next(), None);
}
