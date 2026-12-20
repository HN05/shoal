use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[tokio::test]
async fn the_corpus_replays_against_a_temporary_daemon() {
    let corpus = corpus("completion").unwrap();
    replay().corpus(&corpus).await.unwrap();
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[tokio::test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
async fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).await.unwrap();
}

/// An undo that withdraws the completion but leaves the threads it closed
/// closed.
fn undo_without_reopening<'a>(
    code: &'a mut Code,
    picks: &'a Picks,
) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        let (_, id) = code.space(picks)?;
        let taken = (code.manager.store)
            .write(move |tx| Ok(shoal_spaces::spaces::done::take_completion(tx, &id)?.is_some()))
            .await?;
        anyhow::ensure!(taken, "no completion to withdraw");
        Ok(())
    }
    .boxed_local()
}

#[tokio::test]
async fn an_undo_that_leaves_its_threads_closed_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "undoDone" => (name, undo_without_reopening as AwaitedAction<Code>),
        _ => (name, action),
    });
    let replay = AwaitedReplay::new(start, observe, actions);

    let error = replay
        .dir(&corpus("completion").unwrap())
        .await
        .unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `undoDone`"), "{message}");
    assert!(message.contains(".waiting_thread"), "{message}");
}
