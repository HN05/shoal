use crate::queue::tests::{add, dispatch};
use crate::stand_in::Fixture;
use shoal_core::test_support::stalls::guard;

#[tokio::test]
async fn a_pass_with_nothing_to_do_claims_nothing() {
    let fixture = Fixture::new().await;
    // Held, the gate would hold back a pass that claims it.
    let _gate = fixture.agents.claim_admission().await.unwrap();

    guard("the dispatch", dispatch(&fixture)).await;
}

#[tokio::test]
async fn a_pass_with_an_entry_in_the_queue_claims_the_gate() {
    let fixture = Fixture::new().await;
    add(&fixture, "queued").await;
    let gate = fixture.agents.claim_admission().await.unwrap();
    let refused = fixture.agents.claims.refused.notified();

    let release = async {
        refused.await;
        gate.release().await.unwrap();
    };
    guard("the dispatch and the release", async {
        tokio::join!(dispatch(&fixture), release)
    })
    .await;
}
