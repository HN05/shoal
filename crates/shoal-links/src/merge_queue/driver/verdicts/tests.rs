use super::Worked;

fn unread() -> Worked {
    Worked::Unread {
        queue: "forge.example/o/r".into(),
        error: "the forge refused the read".into(),
    }
}

fn unknown() -> Worked {
    Worked::Unknown {
        error: "no checkout".into(),
    }
}

#[test]
fn verdicts_this_machine_cannot_work_out_hold_back_nothing_without_a_required_review() {
    assert_eq!(unread().held_back("o/r", false), None);
    assert_eq!(unknown().held_back("o/r", false), None);
}

#[test]
fn worked_out_verdicts_hold_back_nothing() {
    assert_eq!(Worked::Off.held_back("o/r", true), None);
    assert_eq!(Worked::Verdicts(Vec::new()).held_back("o/r", true), None);
}

#[test]
fn an_unread_queue_holds_back_its_own_prs() {
    let held = unread().held_back("o/r", true).unwrap();

    assert_eq!(
        held,
        "the merge queue of o/r holds back the PRs that only a top-level reviewer \
         cleared, since this machine cannot read its queued PRs: the forge refused the read"
    );
}

#[test]
fn a_queue_this_machine_cannot_name_holds_back_every_queues_prs() {
    let held = unknown().held_back("o/r", true).unwrap();

    assert_eq!(
        held,
        "every merge queue, not only that of o/r, holds back the PRs that only a \
         top-level reviewer cleared, since this machine cannot tell what that queue \
         holds: no checkout"
    );
}
