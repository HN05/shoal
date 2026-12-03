use super::WorkerSteps;

#[tokio::test]
async fn a_refused_late_step_leaves_the_steps_a_drain_waits_for() {
    let steps = WorkerSteps::default();
    let step = steps.enter("worker").await;
    // As a step the worker asked for once it ended, which is refused.
    let late = steps.enter("worker").await;
    drop(late);
    steps.forget_unheld("worker");

    let drained = steps.drained("worker");
    tokio::pin!(drained);
    assert!(futures_util::poll!(drained.as_mut()).is_pending());
    drop(step);
    drained.await;
}

#[tokio::test]
async fn a_worker_no_step_holds_is_forgotten() {
    let steps = WorkerSteps::default();
    drop(steps.enter("earlier-worker").await);
    steps.forget_unheld("earlier-worker");
    assert!(steps.lock().is_empty());
}
