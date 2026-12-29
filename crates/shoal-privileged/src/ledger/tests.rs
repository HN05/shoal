use serde_json::json;

use super::*;
use crate::stand_in::run;

type Tested = Ledger<&'static str, u8, &'static str>;

fn planned(ledger: &mut Tested, id: &str) {
    ledger.plan(run(id), "request", 1).unwrap();
}

#[test]
fn a_run_goes_from_new_through_interrupted_to_settled() {
    let mut ledger = Tested::default();
    let id = run("a");
    assert_eq!(ledger.known(&id, &"request"), Ok(Known::New));

    planned(&mut ledger, "a");
    assert_eq!(ledger.known(&id, &"request"), Ok(Known::Interrupted(1)));

    ledger.settle(&id, Ok(Change::Made("made")));
    let done = Known::Settled(Outcome::Done);
    assert_eq!(ledger.known(&id, &"request"), Ok(done));
    assert_eq!(ledger.records().get(&id), Some(&"made"));
    assert!(ledger.recoverable().is_empty());
}

#[test]
fn a_rejected_run_leaves_the_records_alone() {
    let mut ledger = Tested::default();
    planned(&mut ledger, "a");

    let outcome = ledger.settle(&run("a"), Err("gone".to_owned()));

    assert_eq!(outcome, Outcome::Rejected("gone".to_owned()));
    assert!(ledger.records().is_empty());
}

#[test]
fn an_id_never_names_a_second_run() {
    let mut ledger = Tested::default();
    planned(&mut ledger, "a");
    assert!(ledger.known(&run("a"), &"another").is_err());

    // Enough later runs that the ledger forgets how the first ended.
    ledger.settle(&run("a"), Ok(Change::Made("made")));
    for later in 0..REMEMBERED {
        let id = format!("later-{later}");
        planned(&mut ledger, &id);
        ledger.settle(&run(&id), Err("no".to_owned()));
    }
    assert!(ledger.runs.iter().all(|kept| kept.id != run("a")));
    assert!(ledger.known(&run("a"), &"request").is_err());
}

#[test]
fn forgetting_keeps_the_runs_that_wait() {
    let mut ledger = Tested::default();
    planned(&mut ledger, "waits");
    for later in 0..REMEMBERED + 3 {
        let id = format!("later-{later}");
        planned(&mut ledger, &id);
        ledger.settle(&run(&id), Err("no".to_owned()));
    }

    assert_eq!(ledger.runs.len(), REMEMBERED + 1);
    assert_eq!(ledger.recoverable(), [run("waits")]);
    assert_eq!(ledger.known(&run("later-0"), &"request"), Ok(Known::New));
}

#[test]
fn a_run_that_settles_late_is_remembered_like_a_new_one() {
    let mut ledger = Tested::default();
    planned(&mut ledger, "late");
    for later in 0..REMEMBERED {
        let id = format!("later-{later}");
        planned(&mut ledger, &id);
        ledger.settle(&run(&id), Err("no".to_owned()));
    }

    ledger.settle(&run("late"), Ok(Change::Made("made")));

    let done = Known::Settled(Outcome::Done);
    assert_eq!(ledger.known(&run("late"), &"request"), Ok(done));
    assert_eq!(ledger.known(&run("later-0"), &"request"), Ok(Known::New));
}

#[test]
fn waiting_runs_are_bounded() {
    let mut ledger = Tested::default();
    for waiting in 0..MAX_INTERRUPTED {
        planned(&mut ledger, &format!("w-{waiting}"));
    }
    assert!(ledger.plan(run("more"), "request", 1).is_err());
}

#[test]
fn each_interrupted_run_is_recovered_once() {
    let mut ledger = Tested::default();
    planned(&mut ledger, "a");
    planned(&mut ledger, "b");

    assert_eq!(ledger.recover(&run("a")), Some(1));

    assert_eq!(ledger.recover(&run("a")), None);
    assert_eq!(ledger.recoverable(), [run("b")]);
    let waiting = ledger.known(&run("a"), &"request");
    assert_eq!(waiting, Ok(Known::Interrupted(1)));
}

/// The next release reads what this one wrote.
#[test]
fn a_ledger_keeps_its_stored_form() {
    let mut ledger = Tested::default();
    planned(&mut ledger, "a");
    ledger.settle(&run("a"), Ok(Change::Made("made")));
    planned(&mut ledger, "b");
    ledger.settle(&run("b"), Err("gone".to_owned()));
    planned(&mut ledger, "c");
    let planned = json!({"plan": 1, "left_to_caller": false});

    let stored = json!({
        "format": "1",
        "runs": [
            {"id": "a", "request": "request", "step": {"settled": "done"}},
            {"id": "b", "request": "request", "step": {"settled": {"rejected": "gone"}}},
            {"id": "c", "request": "request", "step": {"planned": planned}},
        ],
        "records": {"a": "made"},
    });
    assert_eq!(serde_json::to_value(&ledger).unwrap(), stored);
}
