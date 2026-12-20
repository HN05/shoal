use anyhow::bail;
use futures_util::FutureExt;

use super::super::tests::{Counter, counted};
use super::*;

fn start() -> LocalBoxFuture<'static, Result<i64>> {
    async { Ok(-1) }.boxed_local()
}

fn observe(n: &i64) -> LocalBoxFuture<'_, Result<Counter>> {
    async move { Ok(Counter { n: *n }) }.boxed_local()
}

fn init<'a>(n: &'a mut i64, _: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        tokio::task::yield_now().await;
        *n = 0;
        Ok(())
    }
    .boxed_local()
}

fn add<'a>(n: &'a mut i64, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        *n += picks.get::<i64>("by")?;
        Ok(())
    }
    .boxed_local()
}

fn add_twice<'a>(n: &'a mut i64, picks: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async move {
        *n += 2 * picks.get::<i64>("by")?;
        Ok(())
    }
    .boxed_local()
}

fn log<'a>(_: &'a mut i64, _: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async { Ok(()) }.boxed_local()
}

fn refuse<'a>(_: &'a mut i64, _: &'a Picks) -> LocalBoxFuture<'a, Result<()>> {
    async { bail!("refused") }.boxed_local()
}

fn replay(add: AwaitedAction<i64>) -> AwaitedReplay<i64, Counter> {
    let init = init as AwaitedAction<i64>;
    AwaitedReplay::new(start, observe, [("init", init), ("add", add), ("log", log)])
}

#[tokio::test]
async fn a_trace_the_awaited_code_agrees_with_replays_each_step() {
    let replayed = replay(add).trace("counted", &counted()).await.unwrap();

    let steps = BTreeMap::from([("init", 1), ("add", 2), ("log", 1)]);
    assert_eq!(replayed, Replayed(steps));
}

#[tokio::test]
async fn awaited_code_that_disagrees_names_the_step_and_where_the_states_differ() {
    let error = replay(add_twice).trace("counted", &counted()).await;

    let message = format!("{:#}", error.unwrap_err());
    let names = "trace counted, step 1, action `add`";
    assert!(message.contains(names), "{message}");
    assert!(
        message.contains("disagrees with the spec at .n"),
        "{message}"
    );
}

#[tokio::test]
async fn awaited_code_that_refuses_the_step_fails_the_replay() {
    let error = replay(refuse).trace("counted", &counted()).await;

    let message = format!("{:#}", error.unwrap_err());
    assert!(message.contains("step 1, action `add`"), "{message}");
    assert!(message.contains("refused"), "{message}");
}
