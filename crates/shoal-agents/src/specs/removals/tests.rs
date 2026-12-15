use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{Action, REPLAY_TRACES, Replay, corpus};
use std::path::Path;

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
struct Snapshot {
    present: bool,
    completed: bool,
    transferring: bool,
    admitted: bool,
}

fn replay() -> Replay<Snapshot, Snapshot> {
    let actions: [(&str, Action<Snapshot>); 8] = [
        ("init", |s, _| {
            *s = Snapshot {
                present: true,
                ..Snapshot::default()
            };
            Ok(())
        }),
        ("finish", |s, _| {
            s.completed = true;
            Ok(())
        }),
        ("commit", |s, _| {
            s.completed = false;
            Ok(())
        }),
        ("remove", |s, _| {
            s.present = false;
            Ok(())
        }),
        ("restore", |s, _| {
            s.present = true;
            s.completed = false;
            Ok(())
        }),
        ("claim", |s, _| {
            s.transferring = true;
            Ok(())
        }),
        ("report", |s, _| {
            s.transferring = false;
            Ok(())
        }),
        ("poll", |s, _| {
            s.admitted = crate::queue::blockers::elsewhere::tests::admission(
                s.present,
                s.completed,
                s.transferring,
            );
            Ok(())
        }),
    ];
    Replay::new(Snapshot::default, Snapshot::clone, actions)
}

#[test]
fn removal_traces_replay_against_admission() {
    replay().corpus(&corpus("removals").unwrap()).unwrap();
}

#[test]
#[ignore = "scripts/spec_traces.py fresh runs it"]
fn fresh_traces_replay() {
    let traces = std::env::var_os(REPLAY_TRACES).unwrap();
    replay().dir(Path::new(&traces)).unwrap();
}
