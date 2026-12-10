//! A firing's launch, which its run records before it goes out.
use shoal_protocol::triggers::RunOutcome;

use crate::stand_in::Fixture;
use crate::triggers::tests::fire;

const HOURLY: &str = "[triggers.check]\non = 'timer'\nevery = '1h'\nmode = 'chat'\n\
                      agent = 'claude'\ntask = 'Check'\n";

#[tokio::test]
async fn a_firing_s_launch_names_its_firing_and_its_run_settles() {
    let fixture = Fixture::new(HOURLY).await;
    let run = fire(&fixture, "check").await.unwrap();

    assert_eq!(run.outcome, RunOutcome::Started);
    let firings = fixture.recorded.firings.lock().unwrap().clone();
    assert_eq!(firings.values().collect::<Vec<_>>(), [run.space_id.as_ref().unwrap()]);
}
