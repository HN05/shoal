use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use super::*;
use crate::{
    daemon::{AlertRecords, LinkRecords, Records, SpaceRecords},
    escalation::{
        SWEEP,
        tests::{directory, thread},
    },
    stand_in::{self, StandIn},
    test_support::join_stand_in,
    time::UnixTime,
};
use shoal_daemon_base::{Absent, approval_requests::ApprovalRequestExt};
use shoal_protocol::{
    approvals::{ActionSpecification, Specification, Target},
    config::{permissions::PermissionKey, repo::Lifetime},
    hub::link::{Call, Reply},
    threads::Thread,
};
use shoal_store::test_support::{seeds, watches::wait};

#[derive(Default)]
struct Inputs {
    requests: Mutex<Vec<ApprovalRequest>>,
    threads: Mutex<Vec<Thread>>,
    reads: Mutex<Vec<Key>>,
}

impl Records for Inputs {
    fn waiting(&self) -> &dyn WaitingRecords {
        self
    }
    fn spaces(&self) -> &dyn SpaceRecords {
        &Absent
    }
    fn worktrees(&self) -> &dyn crate::daemon::WorktreeRecords {
        &Absent
    }
    fn alerts(&self) -> &dyn AlertRecords {
        &Absent
    }
    fn links(&self) -> &dyn LinkRecords {
        &Absent
    }
}

impl WaitingRecords for Inputs {
    fn interests(&self) -> Vec<Interest> {
        vec![Interest::all::<ThreadNumberKind>()]
    }

    fn decided_by(&self, _: &State, space: &SpaceId) -> Vec<Key> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.decider.as_ref() == Some(space))
            .map(|r| Key::new(r.key.as_str()))
            .collect()
    }

    fn threads_involving(&self, _: &State, space: &SpaceId) -> Vec<i64> {
        self.threads
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.holder.is(space))
            .map(|t| t.id)
            .collect()
    }

    fn pending_requests(
        &self,
        _: &Read<'_>,
        keys: Option<&HashSet<Key>>,
    ) -> Result<Vec<ApprovalRequest>> {
        let requests = self.requests.lock().unwrap();
        let mut reads = self.reads.lock().unwrap();
        Ok(requests
            .iter()
            .filter(|r| {
                let key = Key::new(r.key.as_str());
                if keys.is_some_and(|keys| !keys.contains(&key)) {
                    return false;
                }
                reads.push(key);
                true
            })
            .cloned()
            .collect())
    }

    fn waiting_threads(&self, _: &Read<'_>, ids: Option<&HashSet<i64>>) -> Result<Vec<Thread>> {
        let threads = self.threads.lock().unwrap();
        let mut reads = self.reads.lock().unwrap();
        Ok(threads
            .iter()
            .filter(|t| {
                if ids.is_some_and(|ids| !ids.contains(&t.id)) {
                    return false;
                }
                reads.push(shoal_store::thread_numbers::key(t.id));
                true
            })
            .cloned()
            .collect())
    }
}

async fn fixture() -> Result<(tempfile::TempDir, Hub, Arc<Inputs>)> {
    let root = tempfile::tempdir()?;
    let mut hub = Arc::into_inner(stand_in::hub(&root, Default::default()).await).unwrap();
    let inputs = Arc::new(Inputs::default());
    hub.records = inputs.clone();
    Ok((root, hub, inputs))
}

pub(in crate::escalation) fn request(key: &str, decider: &str) -> ApprovalRequest {
    let mut request = ApprovalRequest::new(
        &"chat".into(),
        Target::Action(PermissionKey::Admin),
        "review",
        Specification::Action(ActionSpecification::named("review")),
        Lifetime::Workspace,
        None,
    );
    request.key = key.into();
    request.decider = Some(decider.into());
    request
}

#[tokio::test]
async fn reassignment_changes_which_space_wakes_a_request() -> Result<()> {
    let (_root, hub, inputs) = fixture().await?;
    *inputs.requests.lock().unwrap() = vec![request("one", "old"), request("two", "holder")];
    inputs.threads.lock().unwrap().push(thread("holder"));
    let mut index = Candidates::default();
    let mut watch = hub.watch_candidates();
    let count = Arc::new(AtomicUsize::default());
    let calls = count.clone();
    let _link = join_stand_in(&hub, "here", move |call| {
        assert!(matches!(call, Call::Directory), "{call:?}");
        calls.fetch_add(1, Ordering::Relaxed);
        let mut online = directory();
        online.machines[0].connected = true;
        Reply::Directory(online)
    })
    .await;
    hub.refresh_candidates(&mut index, None).await?;
    inputs.reads.lock().unwrap().clear();
    let waiting = wait(&mut watch);
    hub.store
        .write(|tx| {
            seeds::removed_files(tx, &"chat".into(), UnixTime::EPOCH);
            Ok(())
        })
        .await?;
    assert_eq!(waiting.wakes(), 0);
    drop(waiting);
    assert_eq!(watch.drain(), None);

    inputs.requests.lock().unwrap()[0].decider = Some("new".into());
    hub.store
        .write(|tx| seeds::bare_space(tx, &"new".into()))
        .await?;
    let keys = index.affected(&hub, watch.drain().unwrap(), Keys::default());
    hub.escalate_once(&StandIn::default(), &mut index, &mut watch, keys)
        .await?;
    assert_eq!(
        std::mem::take(&mut *inputs.reads.lock().unwrap()),
        [Key::from("one")]
    );
    assert_eq!(count.load(Ordering::Relaxed), 0);
    hub.store
        .write(|tx| seeds::bare_space(tx, &"old".into()))
        .await?;
    let keys = index
        .affected(&hub, watch.drain().unwrap(), Keys::default())
        .unwrap();
    assert!(keys.is_empty());

    inputs.requests.lock().unwrap()[0].decider = Some("holder".into());
    let changes = Changes::Keys([("requests", Key::from("one"))].into());
    let keys = index.affected(&hub, changes, Keys::default());
    hub.escalate_once(&StandIn::default(), &mut index, &mut watch, keys)
        .await?;
    assert_eq!(
        std::mem::take(&mut *inputs.reads.lock().unwrap()),
        [Key::from("one")]
    );
    assert_eq!(count.load(Ordering::Relaxed), 1);
    let mut rebuilt = Candidates::default();
    hub.refresh_candidates(&mut rebuilt, None).await?;
    assert_eq!(index.requests, rebuilt.requests);
    assert_eq!(index.threads, rebuilt.threads);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_sweep_after_an_unreachable_hub_passes_a_waiting_turn_once() -> Result<()> {
    let (_root, hub, inputs) = fixture().await?;
    inputs.threads.lock().unwrap().push(thread("holder"));
    let mut index = Candidates::default();
    let mut watch = hub.watch_candidates();
    let daemon = StandIn::default()
        .without_spaces()
        .telling_user(&hub.notifications);
    let calls = Arc::new(AtomicUsize::default());
    let count = calls.clone();
    let _link = join_stand_in(&hub, "here", move |call| {
        assert!(matches!(call, Call::Directory), "{call:?}");
        match count.fetch_add(1, Ordering::Relaxed) {
            0 => Reply::Left,
            _ => Reply::Directory(directory()),
        }
    })
    .await;
    let start = tokio::time::Instant::now();
    let marked = tokio::select! {
        () = hub.escalate_waiting(&daemon) => panic!("escalation stopped"),
        changes = watch.changed() => changes,
    };
    assert!(start.elapsed() >= SWEEP, "{:?}", start.elapsed());
    assert_eq!(hub.notifications.unread().await?, 1);
    let rebuilt = hub.refresh_candidates(&mut index, None).await?;
    assert!(rebuilt.is_empty());
    assert!(
        index
            .affected(&hub, marked, Keys::default())
            .unwrap()
            .is_empty()
    );
    let before = calls.load(Ordering::Relaxed);
    let sweep = index.sweep();
    hub.escalate_once(&daemon, &mut index, &mut watch, Some(sweep))
        .await?;
    assert_eq!(calls.load(Ordering::Relaxed), before);
    inputs.threads.lock().unwrap().clear();
    hub.store
        .write(|tx| {
            seeds::thread_number(tx, 1, 1);
            Ok(())
        })
        .await?;
    let keys = index.affected(&hub, watch.drain().unwrap(), Keys::default());
    hub.escalate_once(&daemon, &mut index, &mut watch, keys)
        .await?;
    assert_eq!(hub.store.state().all::<EscalationKind>().count(), 0);
    assert!(index.sweep().is_empty());
    assert_eq!(calls.load(Ordering::Relaxed), before);
    Ok(())
}

#[tokio::test]
async fn an_answer_while_the_directory_is_in_flight_prevents_escalation() -> Result<()> {
    use crate::{
        membership,
        test_support::{answering_async, joined, serve_welcomed},
    };
    let (_root, hub, inputs) = fixture().await?;
    hub.store
        .write(|tx| membership::save(tx, &joined("here", false)))
        .await?;
    inputs.threads.lock().unwrap().push(thread("holder"));
    let store = hub.store.clone();
    let link = answering_async(move |call| {
        assert!(matches!(call, Call::Directory), "{call:?}");
        inputs.threads.lock().unwrap().clear();
        let store = store.clone();
        async move {
            store
                .write(|tx| {
                    seeds::thread_number(tx, 1, 1);
                    Ok(())
                })
                .await
                .unwrap();
            Reply::Directory(directory())
        }
    });
    serve_welcomed(&hub, link.opener.clone()).await;
    let mut watch = hub.watch_candidates();
    let mut index = Candidates::default();
    hub.escalate_once(&StandIn::default(), &mut index, &mut watch, None)
        .await?;
    assert!(index.sweep().is_empty());
    assert_eq!(hub.store.state().all::<EscalationKind>().count(), 0);
    Ok(())
}
