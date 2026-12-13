use super::*;
use crate::test_support::with_machines;

fn link(token: u64, run: &str) -> OpenLink {
    OpenLink {
        token,
        run: run.to_owned(),
    }
}

#[test]
fn a_link_reads_open_only_in_the_run_that_registered_it_until_it_ends() {
    let mut db = with_machines(&["laptop"]);
    let laptop = MemberId::from("laptop".to_owned());
    let tx = crate::test_support::write(&mut db).unwrap();
    set_leaving(&tx, &laptop, true).unwrap();
    opened(&tx, &laptop, link(1, "now")).unwrap();
    assert!(is_open(&tx.state(), &laptop, "now"));
    assert!(!is_open(&tx.state(), &laptop, "later"));
    assert!(!is_leaving(&tx.state(), &laptop));
    opened(&tx, &laptop, link(2, "now")).unwrap();
    closed(&tx, &laptop, &link(1, "now")).unwrap();
    assert!(is_open(&tx.state(), &laptop, "now"));
    closed(&tx, &laptop, &link(2, "now")).unwrap();
    assert!(!is_open(&tx.state(), &laptop, "now"));
}

#[test]
fn an_older_link_recorded_after_a_newer_one_leaves_the_newer_open() {
    let mut db = with_machines(&["laptop"]);
    let laptop = MemberId::from("laptop".to_owned());
    let tx = crate::test_support::write(&mut db).unwrap();
    opened(&tx, &laptop, link(2, "now")).unwrap();
    opened(&tx, &laptop, link(1, "now")).unwrap();
    closed(&tx, &laptop, &link(1, "now")).unwrap();
    assert!(is_open(&tx.state(), &laptop, "now"));
    opened(&tx, &laptop, link(1, "later")).unwrap();
    assert!(is_open(&tx.state(), &laptop, "later"));
}
