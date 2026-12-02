use shoal_ids::space_ids::SpaceId;
use shoal_store::test_support::seeds;

use crate::follow_ups::{FollowUp, FollowUps};
use crate::stand_in::Fixture;
use crate::time::UnixTime;

#[tokio::test]
async fn deleting_a_record_passes_on_what_it_decided_and_announces_its_threads() {
    let manager = Fixture::new().await;
    let records = manager.spaces.records.clone();

    let deleted = (manager.store)
        .write(move |tx| {
            let root = std::path::Path::new("/root");
            seeds::chat(
                tx,
                &shoal_protocol::test_support::chat("c", None, "chat", root),
            )?;
            let times = (UnixTime::EPOCH, UnixTime::EPOCH);
            let cause = crate::model::EventCause::Manual;
            super::delete_record(tx, &*records, &"c".into(), cause, times)
        })
        .await
        .unwrap();

    let released = crate::approvals::Released {
        above: SpaceId::root(),
        requests: Vec::new(),
    };
    let threads = shoal_daemon_base::signals::Wake::Threads;
    let closing = shoal_coordination::follow_ups::FollowUps::wake(threads);
    let expected =
        FollowUps::call(FollowUp::PassOnReleased(released)).then(FollowUp::Coordination(closing));
    assert_eq!(deleted.follow_ups, expected);
}
