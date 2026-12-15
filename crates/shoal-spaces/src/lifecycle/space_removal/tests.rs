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
            let id = SpaceId::from("c");
            super::delete_record(
                tx,
                &*records,
                (&id, std::slice::from_ref(&id)),
                cause,
                times,
            )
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

#[tokio::test]
async fn the_last_holder_s_record_refuses_a_worktree_its_step_did_not_hold() {
    let manager = Fixture::new().await;
    let [first, second] = ["first", "second"].map(SpaceId::from);
    let (held, holders) = (SpaceId::from("worker"), [first.clone(), second.clone()]);
    (manager.store)
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", held.as_str(), "held")?;
            for holder in &holders {
                let root = std::path::Path::new("/root");
                let chat = shoal_protocol::test_support::chat(holder.as_str(), None, "chat", root);
                seeds::chat(tx, &chat)?;
            }
            let worktree = shoal_store::spaces::worktree_of(&tx.state(), &held).unwrap();
            for holder in &holders {
                let read = crate::model::Access::Read;
                crate::accesses::records::grant(tx, holder, &worktree, read, true);
            }
            // Its worker left it to the holders.
            crate::accesses::records::end(tx, &held, &worktree);
            crate::spaces::records::work_in(tx, &held, None);
            Ok(())
        })
        .await
        .unwrap();
    // Each removal planned while the other holder still held it.
    let delete = |id: SpaceId| {
        let records = manager.spaces.records.clone();
        manager.store.write(move |tx| {
            let times = (UnixTime::EPOCH, UnixTime::EPOCH);
            let cause = crate::model::EventCause::Manual;
            let taken = std::slice::from_ref(&id);
            super::delete_record(tx, &*records, (&id, taken), cause, times).map(|_| ())
        })
    };

    delete(first).await.unwrap();
    let refused = delete(second).await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(
        error.contains("with no space that works there or holds it"),
        "{error}"
    );
}

#[tokio::test]
async fn a_space_a_removal_holds_takes_no_new_work() {
    let manager = Fixture::new().await;
    let id = SpaceId::from("work");
    let seeded = id.clone();
    (manager.store)
        .write(move |tx| seeds::ready_workspace(tx, "repo", seeded.as_str(), "fix").map(drop))
        .await
        .unwrap();
    manager.spaces.require_taking_work(&id).await.unwrap();

    let _held = manager.spaces.space_removals.reserve(&id).unwrap();

    let refused = manager.spaces.require_taking_work(&id).await.unwrap_err();
    assert!(refused.to_string().contains("being removed"), "{refused:#}");
}
