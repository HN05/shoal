use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::replay;

#[tokio::test]
async fn saved_watches_traces_match_the_daemon() {
    let traces = corpus("saved_watches").unwrap();
    replay().corpus(&traces).await.unwrap();
}

#[tokio::test]
#[ignore = "scripts/spec_traces.py fresh runs it"]
async fn fresh_traces_replay() {
    let traces = std::env::var_os(REPLAY_TRACES).unwrap();
    replay().dir(Path::new(&traces)).await.unwrap();
}
