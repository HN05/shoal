use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::replay;

#[test]
fn switch_traces_match_edit_assignments() {
    replay().corpus(&corpus("switches").unwrap()).unwrap();
}

#[test]
#[ignore = "scripts/spec_traces.py fresh runs it"]
fn fresh_traces_replay() {
    let traces = std::env::var_os(REPLAY_TRACES).unwrap();
    replay().dir(Path::new(&traces)).unwrap();
}
