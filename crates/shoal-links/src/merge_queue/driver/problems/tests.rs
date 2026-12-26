use shoal_ids::repository_ids::RepositoryId;

use super::Problems;
use crate::merge_queue::driver::Drive;

fn stopped(reason: &str) -> Drive {
    Drive::Stopped(reason.to_owned())
}

#[test]
fn the_user_hears_a_reason_once_and_again_after_the_queue_ran() {
    let (problems, repo) = (Problems::default(), RepositoryId::from("repo"));
    let news = |drive: Drive| problems.news(&repo, &drive);

    assert_eq!(news(stopped("no login")).as_deref(), Some("no login"));
    assert_eq!(news(stopped("no login")), None);
    assert_eq!(
        news(stopped("the forge lacks checks")).as_deref(),
        Some("the forge lacks checks")
    );
    assert_eq!(news(Drive::Driven { unread: Vec::new() }), None);
    assert_eq!(
        news(stopped("the forge lacks checks")).as_deref(),
        Some("the forge lacks checks")
    );
    assert_eq!(news(Drive::Off), None);
    assert_eq!(
        news(stopped("the forge lacks checks")).as_deref(),
        Some("the forge lacks checks")
    );
}

#[test]
fn each_repository_hears_of_its_own_queue() {
    let problems = Problems::default();
    let (one, other) = (RepositoryId::from("one"), RepositoryId::from("other"));

    assert!(problems.news(&one, &stopped("no login")).is_some());
    assert!(problems.news(&other, &stopped("no login")).is_some());
    assert!(problems.news(&one, &stopped("no login")).is_none());
}
