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
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    set_leaving(&tx, &laptop, true).unwrap();
    opened(&tx, &laptop, link(1, "now")).unwrap();
    assert!(is_open(&tx, &laptop, "now").unwrap());
    assert!(!is_open(&tx, &laptop, "later").unwrap());
    // A link opened again is back, so no longer leaving.
    assert!(!is_leaving(&tx, &laptop).unwrap());
    // The end of a link a newer one replaced leaves the newer open.
    opened(&tx, &laptop, link(2, "now")).unwrap();
    closed(&tx, &laptop, &link(1, "now")).unwrap();
    assert!(is_open(&tx, &laptop, "now").unwrap());
    closed(&tx, &laptop, &link(2, "now")).unwrap();
    assert!(!is_open(&tx, &laptop, "now").unwrap());
}

#[test]
fn an_older_link_recorded_after_a_newer_one_leaves_the_newer_open() {
    let mut db = with_machines(&["laptop"]);
    let laptop = MemberId::from("laptop".to_owned());
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    // The newer admission records its link first.
    opened(&tx, &laptop, link(2, "now")).unwrap();
    opened(&tx, &laptop, link(1, "now")).unwrap();
    closed(&tx, &laptop, &link(1, "now")).unwrap();
    assert!(is_open(&tx, &laptop, "now").unwrap());
    // A link of a later run replaces one of an earlier run, whatever its token.
    opened(&tx, &laptop, link(1, "later")).unwrap();
    assert!(is_open(&tx, &laptop, "later").unwrap());
}
