use shoal_protocol::hub::polls::{GateAnnouncement, GateSource, GateVerdict};
use shoal_refs::CommitId;

use super::{Hearing, holds, verdicts};

const QUEUE: &str = "forge.example/o/r";
const PR: &str = "https://forge.example/o/r/pulls/1";

fn head() -> CommitId {
    "a1".into()
}

fn verdict(source: GateSource, head: &str, cleared: bool) -> GateVerdict {
    GateVerdict {
        pr: PR.to_owned(),
        head: head.into(),
        source,
        cleared,
    }
}

fn owner(cleared: bool) -> GateVerdict {
    verdict(GateSource::Owner, "a1", cleared)
}

fn reviewer(cleared: bool) -> GateVerdict {
    verdict(GateSource::Reviewer, "a1", cleared)
}

fn announcing(verdicts: Vec<GateVerdict>) -> Option<GateAnnouncement> {
    Some(GateAnnouncement {
        verdicts,
        unread: Vec::new(),
    })
}

/// Whether the gate holds at `head()` over what each machine announces.
fn heard(machines: &[Option<GateAnnouncement>]) -> bool {
    holds(&verdicts(Hearing::Heard(machines), QUEUE, PR), &head())
}

#[test]
fn a_pr_nobody_announces_stays_out() {
    assert!(!heard(&[announcing(Vec::new())]));
}

#[test]
fn an_owner_that_clears_the_head_lets_the_pr_in() {
    assert!(heard(&[announcing(vec![owner(true)])]));
}

#[test]
fn an_owner_with_open_findings_keeps_it_out_whatever_a_reviewer_says() {
    assert!(!heard(&[
        announcing(vec![owner(false)]),
        announcing(vec![reviewer(true)])
    ]));
}

#[test]
fn every_owner_must_clear_the_head() {
    let owners = |second| {
        [
            announcing(vec![owner(true)]),
            announcing(vec![owner(second)]),
        ]
    };
    assert!(!heard(&owners(false)));
    assert!(heard(&owners(true)));
}

#[test]
fn a_verdict_on_another_head_clears_nothing() {
    assert!(!heard(&[announcing(vec![verdict(
        GateSource::Owner,
        "a0",
        true
    )])]));
    assert!(!heard(&[announcing(vec![verdict(
        GateSource::Reviewer,
        "a0",
        true
    )])]));
}

#[test]
fn without_an_owner_its_reviewers_decide() {
    assert!(heard(&[announcing(vec![reviewer(true)])]));
    assert!(!heard(&[announcing(vec![reviewer(false)])]));
    assert!(!heard(&[announcing(vec![reviewer(true), reviewer(false)])]));
}

#[test]
fn verdicts_on_other_prs_say_nothing_of_this_one() {
    let other = GateVerdict {
        pr: "https://forge.example/o/r/pulls/2".to_owned(),
        ..owner(false)
    };
    assert!(heard(&[announcing(vec![other, reviewer(true)])]));
}

#[test]
fn a_reviewer_waits_for_a_machine_that_has_not_worked_its_verdicts_out() {
    let reviewing = announcing(vec![reviewer(true)]);
    assert!(!heard(&[reviewing.clone(), None]));
    let unread = Some(GateAnnouncement {
        verdicts: Vec::new(),
        unread: vec![QUEUE.to_owned()],
    });
    assert!(!heard(&[reviewing.clone(), unread]));
    let other_queue = Some(GateAnnouncement {
        verdicts: Vec::new(),
        unread: vec!["forge.example/o/other".to_owned()],
    });
    assert!(heard(&[reviewing, other_queue]));
}

#[test]
fn an_owner_heard_decides_while_others_are_still_unheard() {
    assert!(heard(&[announcing(vec![owner(true)]), None]));
    assert!(!heard(&[announcing(vec![owner(false)]), None]));
}

#[test]
fn a_machine_alone_goes_by_its_own_reviewers_but_one_unheard_does_not() {
    let own = announcing(vec![reviewer(true)]);
    let alone = verdicts(Hearing::Alone(own.as_ref()), QUEUE, PR);
    assert!(holds(&alone, &head()));
    let unheard = verdicts(Hearing::Unheard(own.as_ref()), QUEUE, PR);
    assert!(!holds(&unheard, &head()));
    let owned = announcing(vec![owner(true)]);
    let unheard = verdicts(Hearing::Unheard(owned.as_ref()), QUEUE, PR);
    assert!(holds(&unheard, &head()));
}

#[test]
fn a_machine_alone_whose_read_failed_lets_no_reviewer_through() {
    let own = Some(GateAnnouncement {
        verdicts: vec![reviewer(true)],
        unread: vec![QUEUE.to_owned()],
    });
    let alone = verdicts(Hearing::Alone(own.as_ref()), QUEUE, PR);
    assert!(!holds(&alone, &head()));
}
