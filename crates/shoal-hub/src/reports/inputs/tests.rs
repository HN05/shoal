use std::sync::Arc;

use shoal_protocol::state::AgentState;
use shoal_store::test_support::seeds;

use super::*;
use crate::stand_in::{self, StandIn, summaries::Recorded};

#[tokio::test]
async fn only_a_change_a_summary_reads_wakes_the_report_with_its_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let (counted, _) = watch::channel(0);
    let (_agents, watched) = watch::channel(0);
    let daemon = StandIn::summarizing(Arc::new(Recorded::default()), watched, counted);
    let own = hub.own_member().await.unwrap();
    let mut inputs = Inputs::watch(&hub, &daemon, &Sink::Hub(own));
    let (read, unrelated) = (SpaceId::from("read"), SpaceId::from("unrelated"));
    let spaces = [read.clone(), unrelated.clone()];
    (hub.store)
        .write(move |tx| spaces.iter().try_for_each(|id| seeds::bare_space(tx, id)))
        .await
        .unwrap();
    assert!(inputs.summaries.drain().is_none());
    assert!(inputs.registrations.drain().is_none());
    assert!(inputs.machine_name.drain().is_none());

    let turned = read.clone();
    (hub.store)
        .write(move |tx| {
            seeds::agent_state(tx, &turned, AgentState::Working);
            Ok(())
        })
        .await
        .unwrap();
    let mut pending = Pending::default();
    inputs.take(&hub, &daemon, &mut pending, false).await;
    assert_eq!(pending.spaces, Spaces::Among([read].into()));
    assert!(!pending.holds && !pending.registrations);
}
