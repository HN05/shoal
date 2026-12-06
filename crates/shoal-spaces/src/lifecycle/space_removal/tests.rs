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

/// Saved work of a stopped command for each of `executions`.
fn saved_commands(executions: &[&str]) -> crate::execution::recovery::Saved {
    let commands = (executions.iter())
        .map(|id| crate::execution::recovery::SavedCommand {
            id: (*id).into(),
            argv: vec!["cargo".into(), "test".into()],
        })
        .collect();
    crate::execution::recovery::Saved {
        commands,
        ..Default::default()
    }
}

#[test]
fn saved_work_whose_restore_is_underway_is_recovering() {
    let saved = saved_commands(&["waits", "restores"]);
    let underway = std::collections::HashSet::from(["restores".into()]);
    assert_eq!(
        super::saved_reason(&saved, |_| false, &underway),
        Some(crate::model::CleanupReason::Recovering)
    );
}

#[test]
fn saved_work_nothing_restores_awaits_resume() {
    let saved = saved_commands(&["waits", "cancelled"]);
    let underway = std::collections::HashSet::from(["cancelled".into()]);
    let cancelled =
        |execution: &shoal_ids::execution_ids::ExecutionId| execution.as_str() == "cancelled";
    assert_eq!(
        super::saved_reason(&saved, cancelled, &underway),
        Some(crate::model::CleanupReason::AwaitsResume)
    );
}

#[test]
fn work_that_is_all_excepted_keeps_nothing() {
    let saved = saved_commands(&["idle"]);
    let underway = std::collections::HashSet::from(["idle".into()]);
    assert_eq!(super::saved_reason(&saved, |_| true, &underway), None);
}

mod properties;
