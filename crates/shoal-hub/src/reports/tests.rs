use super::*;
use shoal_core::test_support::stalls::guard;

#[tokio::test]
async fn a_machine_whose_report_cannot_be_built_tells_the_hub_why() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let daemon = StandIn::unreadable_facts("approval request 8.1 has an invalid record");
    let reported = hub.report_spaces(&daemon, Sink::Hub(own.clone())).await;
    assert!(reported.is_err());
    let unreported = hub.capacities.unreported(&own, None).unwrap();
    assert_eq!(unreported.failed, Unreportable::Report);
    assert!(
        unreported
            .error
            .contains("approval request 8.1 has an invalid record"),
        "{unreported}"
    );
}

#[tokio::test]
async fn a_space_is_listed_only_once_the_hub_took_its_report() {
    use shoal_core::config::Config;

    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Config::default()).await;
    let id = SpaceId::from("parent".to_owned());
    tokio::time::pause();
    assert!(!hub.listed(&id).await);
    let report = async {
        tokio::task::yield_now().await;
        let read = hub.reported.begin();
        hub.reported.took(
            read,
            Arc::new(HashSet::from([id.clone()])),
            Renumbered::new(),
        );
    };
    let (listed, ()) = tokio::join!(hub.listed(&id), report);
    assert!(listed);
}

#[tokio::test]
async fn a_report_read_before_the_wait_does_not_list_the_space() {
    use shoal_core::config::Config;

    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Config::default()).await;
    let id = SpaceId::from("parent".to_owned());
    let read = hub.reported.begin();
    hub.reported.took(
        read,
        Arc::new(HashSet::from([id.clone()])),
        Renumbered::new(),
    );
    tokio::time::pause();
    assert!(!hub.listed(&id).await);
}

#[tokio::test]
async fn a_move_waits_for_a_fresh_report_omitting_every_removed_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let ids = [SpaceId::from("parent"), SpaceId::from("child")];
    tokio::time::pause();
    let before = hub.reported.begin();
    let stale = async {
        hub.reported.took(before, Arc::default(), Renumbered::new());
        tokio::task::yield_now().await;
        hub.reported.begin();
        hub.reported.forget();
        tokio::task::yield_now().await;
        let current = hub.reported.begin();
        hub.reported.took(
            current,
            Arc::new(HashSet::from([ids[1].clone()])),
            Renumbered::new(),
        );
    };
    let (refused, ()) = tokio::join!(biased; hub.report_removals(&ids), stale);
    let error = refused.unwrap_err().to_string();
    assert!(error.contains("records stay here"), "{error}");

    let update = async {
        let read = hub.reported.begin();
        hub.reported.took(read, Arc::default(), Renumbered::new());
    };
    let (confirmed, ()) = tokio::join!(biased; hub.report_removals(&ids), update);
    confirmed.unwrap();
}

#[test]
fn an_asked_report_goes_at_once_and_a_change_settles_first() {
    assert_eq!(settling(true), Duration::ZERO);
    assert_eq!(settling(false), SETTLE);
}

#[tokio::test]
async fn a_wait_for_a_listing_asks_for_a_report() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let (counted, _) = watch::channel(0);
    let (_agents, watched) = watch::channel(0);
    let daemon = std::sync::Arc::new(StandIn::reporting(watched, counted));
    let mut taken = hub.reported.taken.subscribe();
    let (_measuring, measured) = watch::channel(Measured::default());
    let mut reporting = tokio::spawn({
        let (hub, daemon) = (hub.clone(), daemon.clone());
        async move {
            let sink = Sink::Hub(own);
            hub.report_changes(&*daemon, &sink, measured).await
        }
    });
    while_reporting(&mut reporting, taken.changed())
        .await
        .unwrap();
    let first = taken.borrow_and_update().read;
    let waiting = tokio::spawn({
        let hub = hub.clone();
        async move { hub.listed(&SpaceId::from("absent".to_owned())).await }
    });
    while_reporting(&mut reporting, taken.changed())
        .await
        .unwrap();
    assert!(taken.borrow().read > first);
    waiting.abort();
    reporting.abort();
}

#[tokio::test]
async fn a_repository_registered_here_measures_the_capacity_again() {
    use shoal_core::config::Config;
    use shoal_protocol::model::Repository;

    use crate::stand_in::{self, Registered, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let (counted, _) = watch::channel(0);
    let (_agents, watched) = watch::channel(0);
    let daemon = std::sync::Arc::new(StandIn::reporting(watched, counted));
    let mut reported = hub.reported.taken.subscribe();
    let (_measuring, measured) = watch::channel(Measured::default());
    let mut reporting = tokio::spawn({
        let (hub, daemon) = (hub.clone(), daemon.clone());
        async move {
            let sink = Sink::Hub(own);
            hub.report_changes(&*daemon, &sink, measured).await
        }
    });
    while_reporting(&mut reporting, reported.changed())
        .await
        .unwrap();
    // Wait from before the change, so the wake counts however it notifies.
    let mut remeasured = std::pin::pin!(hub.remeasure.notified());
    remeasured.as_mut().enable();
    let repository = Repository {
        id: "lone".into(),
        number: 1.into(),
        path: root.path().join("lone"),
        source: "https://example.com/owner/lone".into(),
        last_used: 0,
        name: Some("lone".into()),
        workspaces_dir: root.path().join("lone-workspaces"),
        contribution: false,
        shared_url: None,
        origin: None,
    };
    daemon.register(Registered {
        repository: repository.clone(),
        local_config: None,
    });
    // The store write registering makes wakes the report.
    (hub.store)
        .write(move |tx| shoal_store::test_support::seeds::repository(tx, &repository))
        .await
        .unwrap();
    while_reporting(&mut reporting, remeasured).await;
    reporting.abort();
}

#[tokio::test]
async fn a_first_report_names_the_origin_its_read_finds_for_a_record_without_one() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, Registered, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let (counted, _) = watch::channel(0);
    let (_agents, watched) = watch::channel(0);
    let daemon = StandIn::reporting(watched, counted);
    let repository = shoal_protocol::test_support::repository("app", root.path());
    daemon.register(Registered {
        repository: repository.clone(),
        local_config: None,
    });
    let origin = "https://forge.example/team/app.git";
    daemon.origin_reads(&repository.id, origin);
    let mut remeasured = std::pin::pin!(hub.remeasure.notified());
    remeasured.as_mut().enable();
    let mut reporting = Reporting::default();
    hub.read_reporting(&daemon, &mut reporting).await.unwrap();
    let origins: Vec<_> = (reporting.registered.iter())
        .map(|registered| registered.repository.url.as_deref())
        .collect();
    assert_eq!(origins, [Some(origin)]);
    guard(
        "the capacity measured again with the origins read",
        remeasured,
    )
    .await;
}

async fn while_reporting<T>(
    reporting: &mut tokio::task::JoinHandle<Result<()>>,
    wait: impl Future<Output = T>,
) -> T {
    let waiting = async {
        tokio::select! {
            waited = wait => waited,
            ended = reporting => panic!("the report ended: {ended:?}"),
        }
    };
    guard("the wait's end", waiting).await
}

#[test]
fn a_space_settles_once_an_answer_lists_it_without_another_number() {
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    let taken = |listed: &[&SpaceId], renumbered: &[(&SpaceId, u32)]| Taken {
        read: 1,
        spaces: Some(Arc::new(listed.iter().map(|id| (*id).clone()).collect())),
        renumbered: (renumbered.iter())
            .map(|(id, number)| ((*id).clone(), SpaceNumber::new(*number)))
            .collect(),
    };
    let number = SpaceNumber::new(1);
    assert!(!taken(&[&other], &[]).settles(&space, number), "not listed");
    assert!(taken(&[&space], &[(&other, 7)]).settles(&space, number));
    assert!(
        !taken(&[&space], &[(&space, 7)]).settles(&space, number),
        "a space here kept it from taking 7"
    );
    assert!(
        taken(&[&space], &[(&space, 1)]).settles(&space, number),
        "it took the number the answer gave it"
    );
}

#[tokio::test]
async fn an_offline_archive_claim_stays_in_reports_until_acknowledged_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let id = SpaceId::from("gone");
    {
        let hub = crate::stand_in::hub(&root, Default::default()).await;
        let joined = crate::test_support::joined("desk", false);
        hub.store
            .write(move |tx| crate::membership::save(tx, &joined))
            .await
            .unwrap();
        let daemon = crate::stand_in::StandIn::default();
        hub.claim_space(&daemon, &id).await.unwrap();
        hub.store.shutdown().await;
    }
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let held = hub.held().await.unwrap();
    assert_eq!(held.kept.restored, [id]);
    hub.acknowledge_restores(Vec::new(), 0, Default::default())
        .await
        .unwrap();
    assert_eq!(hub.held().await.unwrap().kept.restored, held.kept.restored);
    hub.acknowledge_restores(held.kept.restored, 0, Default::default())
        .await
        .unwrap();
    assert_eq!(
        hub.held().await.unwrap().kept.restored,
        Vec::<SpaceId>::new()
    );
}

#[tokio::test]
async fn a_completion_snapshot_before_a_restore_claim_cannot_release_dependents() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await.unwrap();
    let daemon = crate::stand_in::StandIn::default();
    let id = SpaceId::from("archive");
    let report = async |held, heard| {
        hub.record_report(
            &daemon,
            (&own, Report::Whole(Vec::new()), 0),
            (held, Default::default()),
            heard,
        )
        .await
        .unwrap()
    };
    let before = report(Held::default(), None).await;
    let mut snapshot = Held::default();
    snapshot.kept.completed.push(id.clone());
    hub.record_restore_claim(&own, &id).await.unwrap();
    let stale = report(snapshot.clone(), Some(before.answered_in)).await;
    assert!(stale.refresh_completions);
    assert!(!crate::directory::records::completed_removal(
        &hub.store.state(),
        &id
    ));
    let first = report(snapshot.clone(), None).await;
    assert!(first.refresh_completions);
    assert!(!crate::directory::records::completed_removal(
        &hub.store.state(),
        &id
    ));
    let fresh = report(snapshot, Some(first.answered_in)).await;
    assert!(!fresh.refresh_completions);
    assert!(crate::directory::records::completed_removal(
        &hub.store.state(),
        &id
    ));
}

#[tokio::test]
async fn a_restore_claim_follows_a_reported_removal_before_its_notice_arrives() -> anyhow::Result<()>
{
    use shoal_protocol::hub::notices::{Notice, ThreadChange};
    let root = tempfile::tempdir()?;
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await?;
    let daemon = crate::stand_in::StandIn::default();
    let id = SpaceId::from("archive");
    let member = MemberId::from("desk");
    hub.store
        .write(|tx| {
            crate::test_support::record_machine(
                tx,
                "desk",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            )?;
            let fields = serde_json::json!({"name": "archive", "status": "working", "parent": SpaceId::root()});
            crate::test_support::record_listed_space(tx, "desk", ("archive", 90), &fields)
        })
        .await?;
    let report = Report::Changes {
        changed: Vec::new(),
        removed: vec![id.clone()],
    };
    hub.record_report(&daemon, (&member, report, 12), Default::default(), None)
        .await?;
    let (_, floor) = hub.record_restore_claim(&own, &id).await?;
    assert_eq!(floor, 12);
    let removal = Notice::Threads {
        order: None,
        opener: id,
        change: ThreadChange::Removed { completion: None },
    };
    let reply = hub
        .submit_notice(&member, Some(member.clone()), 12, removal)
        .await?;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    assert_eq!(crate::test_support::held_calls(&hub.store.state()).len(), 1);
    Ok(())
}

#[tokio::test]
async fn an_invalid_report_cannot_exhaust_the_hubs_notice_sequence() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await?;
    let daemon = crate::stand_in::StandIn::default();
    let report = (&own, Report::Whole(Vec::new()), u64::MAX);
    let result = hub
        .record_report(&daemon, report, Default::default(), None)
        .await;
    assert!(result.is_err(), "{result:?}");
    assert_eq!(crate::notices::floor(&hub.store.state()), 0);
    Ok(())
}

mod incremental {
    use std::collections::{BTreeMap, BTreeSet};

    use shoal_protocol::{hub::directory::SpaceSummary, state::AgentState};
    use shoal_store::test_support::seeds;

    use super::*;
    use crate::daemon::SpaceFacts;
    use crate::stand_in::{self, StandIn, summaries::Recorded};

    fn facts(id: &str, number: u32, parent: &SpaceId) -> SpaceFacts {
        let mut space = shoal_protocol::test_support::chat(id, None, "chat", "/".as_ref());
        space.number = SpaceNumber::new(number);
        SpaceFacts {
            space,
            parent: parent.clone(),
            saved: false,
            threads: Vec::new(),
            approvals: Vec::new(),
            running: None,
            stoppable: false,
            works: false,
            awaits_activity: false,
            watches: false,
            own_agent: false,
            agent: false,
            queued: Vec::new(),
            builds: Vec::new(),
            unfinished: None,
            priority: None,
        }
    }

    fn among(ids: &[&SpaceId]) -> Option<BTreeSet<SpaceId>> {
        Some(ids.iter().map(|id| (*id).clone()).collect())
    }

    struct Machine {
        hub: Arc<Hub>,
        daemon: Arc<StandIn>,
        recorded: Arc<Recorded>,
        reporting: tokio::task::JoinHandle<Result<()>>,
        taken: watch::Receiver<Taken>,
        /// The pass of the last report a test waited for.
        last: u64,
        _root: tempfile::TempDir,
        _agents: watch::Sender<u64>,
        _measuring: watch::Sender<Measured>,
    }

    impl Machine {
        /// A machine whose spaces `ids` lie below space 0, the first of
        /// them above the second.
        async fn reporting(ids: &[SpaceId]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let hub = stand_in::hub(&root, Default::default()).await;
            let recorded = Arc::new(Recorded::default());
            for (number, id) in (1..).zip(ids) {
                let parent = match number {
                    2 => ids[0].clone(),
                    _ => SpaceId::root(),
                };
                recorded.put(facts(id.as_str(), number, &parent));
            }
            let spaces = ids.to_vec();
            (hub.store)
                .write(move |tx| spaces.iter().try_for_each(|id| seeds::bare_space(tx, id)))
                .await
                .unwrap();
            let (counted, _) = watch::channel(0);
            let (agents, watched) = watch::channel(0);
            let daemon = Arc::new(StandIn::summarizing(recorded.clone(), watched, counted));
            let (measuring, measured) = watch::channel(Measured::default());
            let taken = hub.reported.watch();
            let reporting = tokio::spawn({
                let (hub, daemon) = (hub.clone(), daemon.clone());
                async move {
                    let own = hub.own_member().await?;
                    hub.report_changes(&*daemon, &Sink::Hub(own), measured)
                        .await
                }
            });
            let mut machine = Self {
                hub,
                daemon,
                recorded,
                reporting,
                taken,
                last: 0,
                _root: root,
                _agents: agents,
                _measuring: measuring,
            };
            machine.report().await;
            assert_eq!(machine.recorded.reads(), [None]);
            machine
        }

        /// Wait for the report after the last one waited for.
        async fn report(&mut self) {
            let last = self.last;
            let reported = self.taken.wait_for(|taken| taken.read > last);
            let read = while_reporting(&mut self.reporting, reported)
                .await
                .unwrap()
                .read;
            self.last = read;
        }

        /// Record a turn state of the space `id`, which its summary reads.
        async fn turn(&self, id: &SpaceId, state: AgentState) {
            let id = id.clone();
            (self.hub.store)
                .write(move |tx| {
                    seeds::agent_state(tx, &id, state);
                    Ok(())
                })
                .await
                .unwrap();
        }

        /// What the hub's directory lists of this machine's spaces, without
        /// the numbers the hub gives them.
        fn listed(&self) -> BTreeMap<SpaceId, String> {
            let state = self.hub.store.state();
            (crate::directory::listed_spaces(&state).into_iter())
                .map(|listed| summary_text(listed.space))
                .collect()
        }

        /// What a whole report would list.
        async fn derived(&self) -> BTreeMap<SpaceId, String> {
            let derived = self.hub.space_summaries(&*self.daemon, None).await;
            (derived.unwrap().into_iter()).map(summary_text).collect()
        }
    }

    fn summary_text(mut summary: SpaceSummary) -> (SpaceId, String) {
        summary.number = SpaceNumber::new(0);
        (summary.id.clone(), serde_json::to_string(&summary).unwrap())
    }

    fn spaces(count: usize) -> Vec<SpaceId> {
        (0..count)
            .map(|index| SpaceId::from(format!("space-{index}")))
            .collect()
    }

    #[tokio::test]
    async fn a_change_with_no_dependents_derives_its_own_summary_however_many_spaces_there_are() {
        let ids = spaces(40);
        let mut machine = Machine::reporting(&ids).await;
        let changed = &ids[7];
        machine.recorded.change(changed, |facts| facts.works = true);
        machine.turn(changed, AgentState::Working).await;
        machine.report().await;
        assert_eq!(machine.recorded.reads(), [among(&[changed])]);
        assert_eq!(machine.listed(), machine.derived().await);
        machine.reporting.abort();
    }

    #[tokio::test]
    async fn a_change_the_spaces_below_read_derives_them_too() {
        let ids = spaces(4);
        let mut machine = Machine::reporting(&ids).await;
        let (parent, child) = (&ids[0], &ids[1]);
        machine
            .recorded
            .change(parent, |facts| facts.own_agent = true);
        machine.turn(parent, AgentState::Working).await;
        machine.report().await;
        assert_eq!(
            machine.recorded.reads(),
            [among(&[parent]), among(&[child])]
        );
        assert_eq!(machine.listed(), machine.derived().await);
        machine.reporting.abort();
    }

    #[tokio::test]
    async fn a_removed_space_leaves_the_listing() {
        let ids = spaces(3);
        let mut machine = Machine::reporting(&ids).await;
        let gone = &ids[2];
        machine.recorded.remove(gone);
        machine.turn(gone, AgentState::Idle).await;
        machine.report().await;
        assert_eq!(machine.recorded.reads(), [among(&[gone])]);
        assert!(!machine.listed().contains_key(gone));
        assert!(!machine.taken.borrow().lists(gone));
        assert_eq!(machine.listed(), machine.derived().await);
        machine.reporting.abort();
    }

    #[tokio::test]
    async fn a_change_during_a_report_reaches_the_next() {
        let ids = spaces(3);
        let mut machine = Machine::reporting(&ids).await;
        let (first, second) = (&ids[1], &ids[2]);
        let released = Arc::new(tokio::sync::Notify::new());
        machine.recorded.hold(Some(released.clone()));
        let recorded = machine.recorded.clone();
        let mut read = std::pin::pin!(recorded.read());
        read.as_mut().enable();
        machine.recorded.change(first, |facts| facts.works = true);
        machine.turn(first, AgentState::Working).await;
        while_reporting(&mut machine.reporting, read).await;
        machine.recorded.change(second, |facts| facts.works = true);
        machine.turn(second, AgentState::Working).await;
        machine.recorded.hold(None);
        released.notify_one();
        machine.report().await;
        machine.report().await;
        assert_eq!(
            machine.recorded.reads(),
            [among(&[first]), among(&[second])]
        );
        assert_eq!(machine.listed(), machine.derived().await);
        machine.reporting.abort();
    }

    #[tokio::test]
    async fn a_new_report_after_a_reconnect_lists_every_space_as_a_whole_one_would() {
        let ids = spaces(3);
        let mut machine = Machine::reporting(&ids).await;
        machine.reporting.abort();
        machine.recorded.change(&ids[0], |facts| facts.works = true);
        machine.recorded.remove(&ids[2]);
        machine.reporting = tokio::spawn({
            let (hub, daemon) = (machine.hub.clone(), machine.daemon.clone());
            let measured = machine._measuring.subscribe();
            async move {
                let own = hub.own_member().await?;
                hub.report_changes(&*daemon, &Sink::Hub(own), measured)
                    .await
            }
        });
        machine.report().await;
        assert_eq!(machine.recorded.reads(), [None]);
        assert_eq!(machine.listed(), machine.derived().await);
        machine.reporting.abort();
    }
}
