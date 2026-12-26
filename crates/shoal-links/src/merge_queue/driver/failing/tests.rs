use anyhow::anyhow;

use super::{Failing, failure, tells};
use crate::merge_queue::driver::lasting::{Met, Trouble};
use crate::merge_queue::driver::{
    Drive,
    observe::{FailedRead, Landing},
};

fn unread(number: u64, error: &str) -> FailedRead {
    FailedRead {
        number,
        error: error.to_owned(),
        landing: None,
    }
}

/// The trouble a completed round met.
fn unwrap_all(met: Met<Failing>) -> Trouble<Failing> {
    match met {
        Met::All(Some(trouble)) => trouble,
        met => panic!("no completed round's trouble: {met:?}"),
    }
}

fn landing(open: &[u64]) -> Landing {
    Landing {
        record: "refs/shoal/queue/main".to_owned(),
        open: open.to_vec(),
    }
}

#[test]
fn a_failed_round_says_why() {
    let drive = Err(anyhow!("list PRs").context("read the queue"));
    let Met::Only(Trouble { message, .. }) = failure("shoal", &drive) else {
        panic!("a failed round tells of the PRs");
    };
    assert!(message.contains("this machine's rounds"), "{message}");
    assert!(message.contains("shoal"), "{message}");
    assert!(message.contains("read the queue: list PRs"), "{message}");
}

#[test]
fn only_a_standby_that_hears_of_another_driver_leaves_the_telling_to_it() {
    let unread = || vec![unread(12, "404 Not Found")];
    let standby = |driven_elsewhere| {
        Ok(Drive::Standby {
            unread: unread(),
            driven_elsewhere,
        })
    };
    assert!(!tells(&standby(true)));
    for drive in [
        standby(false),
        Ok(Drive::Driven { unread: unread() }),
        Ok(Drive::Off),
        Ok(Drive::LeftToOthers),
        Ok(Drive::Stopped("refused".to_owned())),
        Err(anyhow!("list PRs")),
    ] {
        assert!(tells(&drive), "{drive:?}");
    }
}

#[test]
fn a_round_that_went_on_without_prs_names_each_with_its_error() {
    let unread = vec![unread(12, "401 Unauthorized"), unread(14, "404 Not Found")];
    for drive in [
        Drive::Driven {
            unread: unread.clone(),
        },
        Drive::Standby {
            unread: unread.clone(),
            driven_elsewhere: true,
        },
    ] {
        let message = unwrap_all(failure("shoal", &Ok(drive))).message;
        assert!(
            message.contains("pr12: 401 Unauthorized; pr14: 404 Not Found"),
            "{message}"
        );
    }
}

#[test]
fn a_round_that_read_every_pr_failed_in_nothing_and_a_stopped_one_tells_nothing() {
    for drive in [
        Drive::Driven { unread: Vec::new() },
        Drive::Standby {
            unread: Vec::new(),
            driven_elsewhere: true,
        },
        Drive::Off,
        Drive::LeftToOthers,
    ] {
        assert_eq!(
            failure("shoal", &Ok(drive.clone())),
            Met::All(None),
            "{drive:?}"
        );
    }
    let stopped = Drive::Stopped("the forge refused the push".to_owned());
    assert_eq!(failure("shoal", &Ok(stopped)), Met::Unknown);
}

#[test]
fn a_landing_that_waits_for_a_pr_says_the_queue_merges_nothing_and_what_clears_it() {
    let mut landed = unread(12, "404 Not Found");
    landed.landing = Some(landing(&[]));
    let drive = Drive::Driven {
        unread: vec![landed, unread(14, "500 Broken")],
    };
    let message = unwrap_all(failure("shoal", &Ok(drive))).message;
    assert!(message.contains("merges nothing"), "{message}");
    assert!(message.contains("pr12: 404 Not Found."), "{message}");
    assert!(
        message.contains("deleting refs/shoal/queue/main"),
        "{message}"
    );
    assert!(message.contains("goes on without"), "{message}");
    assert!(message.contains("pr14: 500 Broken"), "{message}");
}

#[test]
fn each_pr_and_a_failed_round_are_a_kind_of_trouble_of_their_own() {
    let mut landed = unread(12, "404 Not Found");
    landed.landing = Some(landing(&[]));
    let drive = Drive::Driven {
        unread: vec![landed, unread(14, "500 Broken")],
    };
    let kinds = unwrap_all(failure("shoal", &Ok(drive))).kinds;
    assert_eq!(kinds, [Failing::Landing(12), Failing::Unread(14)]);
    let failed = failure("shoal", &Err(anyhow!("list PRs")));
    let Met::Only(failed) = failed else {
        panic!("a failed round tells of the PRs: {failed:?}");
    };
    assert_eq!(failed.kinds, [Failing::Round]);
}

#[test]
fn a_landing_whose_other_prs_are_still_open_says_to_mark_them_before_deleting_the_record() {
    let message = |open: &[u64]| {
        let mut landed = unread(12, "404 Not Found");
        landed.landing = Some(landing(open));
        let drive = Drive::Driven {
            unread: vec![landed],
        };
        unwrap_all(failure("shoal", &Ok(drive))).message
    };
    let marked = message(&[]);
    assert!(marked.ends_with("without marking it"), "{marked}");
    let unmarked = message(&[13, 14]);
    assert!(
        unmarked.contains("deleting refs/shoal/queue/main"),
        "{unmarked}"
    );
    assert!(
        unmarked.contains("once pr13, pr14 of the same batch"),
        "{unmarked}"
    );
    assert!(
        unmarked.contains("marked merged or loses its label"),
        "{unmarked}"
    );
}
