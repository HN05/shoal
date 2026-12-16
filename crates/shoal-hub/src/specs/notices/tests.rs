use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};
use std::path::Path;

#[test]
fn notice_traces_replay() {
    super::replay().corpus(&corpus("notices").unwrap()).unwrap();
}

#[test]
#[ignore = "CI supplies fresh traces"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).unwrap();
    super::replay().dir(Path::new(&directory)).unwrap();
}
