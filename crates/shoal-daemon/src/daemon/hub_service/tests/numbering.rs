use crate::daemon::scope::Caller;
use anyhow::{Context as _, Result};
use shoal_core::test_support::stalls::guard_within;
use shoal_hub::daemon::SpaceRecords as _;
use shoal_hub::numbering::{forget_unless_joined, keep_spares, next};
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{
    alerts::AlertKind,
    hub::numbering::{Numbering, Renumbering, ReservedRenumbering},
    space_names::{SpaceName, SpaceSelector},
};
use shoal_store::Write;
use shoal_store::test_support::seeds;

use crate::{
    config::permissions::PermissionsConfig,
    daemon::{
        Manager,
        agent_service::tests::queue::{create, register},
        answer::Answer,
        item_numbers::ItemNumber,
        requests, spaces,
        test_support::{self, configure},
    },
    model::Space,
    removal::{InspectionPolicy, UnsavedWork},
    transfer::Carrying,
};
use shoal_hub::test_support::{Linked, join_stand_in, keep_reporting};
use shoal_protocol::events::{EventItem, EventKind};
use shoal_protocol::hub::directory::Report;
use shoal_protocol::hub::link::{Call, Reply};
use shoal_protocol::hub::routing::Vouched;
use shoal_protocol::launches::{Launch, LaunchSource, StartTarget};
use shoal_protocol::protocol::{Body, LaunchAnswer, Operation, RemovalMethod};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;

/// Record a chat `id` as a new space is, and its number.
fn record(
    tx: &Write<'_>,
    records: &dyn shoal_spaces::daemon::Records,
    id: &str,
) -> Result<SpaceNumber> {
    let (id, name) = (SpaceId::from(id), SpaceName::from(id));
    let new = spaces::records::NewSpace {
        labels: &Default::default(),
        id: &id,
        repository_id: None,
        name: &name,
        number: SpaceNumber::default(),
        mode: None,
        narrowing: &PermissionsConfig::default(),
        created_at: crate::time::UnixTime::now(),
        root_dir: Some(std::path::Path::new("/root")),
        worktree: None,
        disposable: false,
        hidden: false,
    };
    seeds::link(
        tx,
        shoal_store::parent_records::ParentLink::top_level(id.clone()),
    );
    spaces::records::record(tx, records, &new)
}

fn spares(numbers: &[u32]) -> Numbering {
    Numbering {
        spares: numbers.iter().copied().map(SpaceNumber::new).collect(),
        ..Numbering::default()
    }
}

#[tokio::test]
async fn a_machine_of_a_hub_numbers_new_spaces_from_its_spares() -> Result<()> {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let records = manager.spaces.records.clone();
    let numbers = (manager.store)
        .write(move |tx| {
            let alone = record(tx, &*records, "alone")?;
            keep_spares(tx, &spares(&[1, 4]))?;
            // A spare a space here holds is passed over, and once none is
            // left a space takes the number above the highest here.
            let numbers = [
                alone,
                record(tx, &*records, "spare")?,
                record(tx, &*records, "above")?,
            ];
            Ok(numbers.map(SpaceNumber::get))
        })
        .await?;
    assert_eq!(numbers, [1, 4, 5]);
    Ok(())
}

#[tokio::test]
async fn a_machine_that_leaves_its_hub_numbers_on_its_own() -> Result<()> {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let numbered = (manager.store)
        .write(|tx| {
            let hub = (
                "https://hub.example.com",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            );
            shoal_hub::test_support::save_membership(tx, "m", "desk", hub)?;
            keep_spares(tx, &spares(&[7]))?;
            forget_unless_joined(tx)?;
            let joined = next(tx, &SpaceId::from("new"))?;
            shoal_hub::membership::revoked(tx, &MemberId::from("m".to_owned()))?;
            forget_unless_joined(tx)?;
            Ok((joined, next(tx, &SpaceId::from("new"))?))
        })
        .await?;
    assert_eq!(numbered, (Some(SpaceNumber::new(7)), None));
    Ok(())
}

#[tokio::test]
async fn a_renumbered_space_takes_its_threads_and_their_waits_along() -> Result<()> {
    let (root, manager) = test_support::manager().await;
    let path = test_support::repository(root.path(), "repo");
    let repo = (manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None))
    .await?;
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let (asker, other) = (create("asker").await?, create("other").await?);
    let selector = SpaceSelector::id(&asker.id);
    let asked = test_support::ask(&manager, &asker.id, "Which database?").await;
    let (item, after) = (asked.number.item, asked.posts[0].id);
    let waiter = tokio::spawn({
        let (manager, selector) = (manager.clone(), selector.clone());
        async move {
            manager
                .coordination
                .await_post(&*manager, Caller::root(), &selector, item, after)
                .await
        }
    });
    // An issue proposal belongs to the repository and names its space as
    // the proposer.
    let (repository, proposer) = (repo.id.clone(), asker.id.clone());
    (manager.store)
        .write(move |tx| {
            let number = ItemNumber {
                space: SpaceNumber::new(1),
                item: 2,
            };
            shoal_coordination::test_support::issue_proposal(
                tx,
                "proposal",
                &repository,
                &proposer,
                number,
            )
        })
        .await?;
    let renumbering = |space: &SpaceId| Numbering {
        spares: Vec::new(),
        renumbered: vec![Renumbering {
            space: space.clone(),
            number: SpaceNumber::new(4),
        }],
        ..Numbering::default()
    };
    manager
        .hub
        .take_numbering(&*manager, renumbering(&asker.id))
        .await?;
    // A number a space here holds is not taken.
    manager
        .hub
        .take_numbering(&*manager, renumbering(&other.id))
        .await?;
    let mut numbers = Vec::new();
    for id in [&asker.id, &other.id] {
        numbers.push(
            manager
                .spaces
                .space(&SpaceSelector::id(id))
                .await?
                .number
                .get(),
        );
    }
    assert_eq!(numbers, [4, 2]);
    let proposal =
        shoal_coordination::test_support::request_number(&manager.store.state(), "proposal");
    assert_eq!(proposal.map(|number| number.space.get()), Some(4));
    let renumbered = ItemNumber {
        space: SpaceNumber::new(4),
        item,
    };
    test_support::answer(&manager, renumbered, "Postgres").await;
    let answered = waiter.await??;
    assert_eq!(answered.posts.last().unwrap().post.text, "Postgres");
    let notifications = manager.notifications.list(false, 50).await?;
    let notice = (notifications.iter())
        .find(|notification| notification.kind == AlertKind::SpaceRenumbered)
        .context("no notice of the renumbering")?;
    assert!(
        notice.message.contains("space s4") && notice.message.contains("not s1"),
        "{}",
        notice.message
    );
    Ok(())
}

#[tokio::test]
async fn an_imported_space_keeps_the_number_the_hub_kept_for_it() -> Result<()> {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    for (id, number) in [("moved", 5), ("taken", 1)] {
        let number = SpaceNumber::new(number);
        manager
            .hub
            .keep_imported_number(&SpaceId::from(id), number)
            .await?;
    }
    let records = manager.spaces.records.clone();
    let numbers = (manager.store)
        .write(move |tx| {
            let numbers = [
                record(tx, &*records, "here")?,
                record(tx, &*records, "moved")?,
                record(tx, &*records, "taken")?,
            ];
            Ok(numbers.map(SpaceNumber::get))
        })
        .await?;
    // A number a space here holds is not kept.
    assert_eq!(numbers, [1, 5, 2]);
    Ok(())
}

#[tokio::test]
async fn a_machine_reserves_the_numbers_it_holds_without_a_space() -> Result<()> {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let records = manager.spaces.records.clone();
    let reserved = (manager.store)
        .write(move |tx| {
            let (gone, here) = (
                record(tx, &*records, "gone")?,
                record(tx, &*records, "here")?,
            );
            // Issue proposals outlive the space that made them, whose number
            // they keep.
            for (key, space, number) in [("of-gone", "gone", gone), ("of-here", "here", here)] {
                let checkout = std::path::Path::new("/").join(key);
                let repository = shoal_protocol::test_support::repository(key, &checkout);
                seeds::repository(tx, &repository)?;
                let item = ItemNumber {
                    space: number,
                    item: 1,
                };
                shoal_coordination::test_support::issue_proposal(
                    tx,
                    key,
                    &key.into(),
                    &space.into(),
                    item,
                )?;
            }
            spaces::records::remove(tx, &SpaceId::from("gone"))?;
            super::super::HubRecords.reserved_numbers(&tx.read())
        })
        .await?;
    assert_eq!(reserved, [SpaceNumber::new(1)]);
    Ok(())
}

#[tokio::test]
async fn a_removed_spaces_proposals_take_the_number_the_hub_gives_their_reservation() -> Result<()>
{
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let records = manager.spaces.records.clone();
    (manager.store)
        .write(move |tx| {
            let gone = record(tx, &*records, "gone")?;
            let here = record(tx, &*records, "here")?;
            let checkout = std::path::Path::new("/repo");
            let repository = shoal_protocol::test_support::repository("repo", checkout);
            seeds::repository(tx, &repository)?;
            for (key, space, number) in [("of-gone", "gone", gone), ("of-here", "here", here)] {
                let item = ItemNumber {
                    space: number,
                    item: 1,
                };
                shoal_coordination::test_support::issue_proposal(
                    tx,
                    key,
                    &"repo".into(),
                    &space.into(),
                    item,
                )?;
            }
            spaces::records::remove(tx, &SpaceId::from("gone"))
        })
        .await?;
    let moving = |from: u32, to: u32| Numbering {
        reserved: vec![ReservedRenumbering {
            from: SpaceNumber::new(from),
            to: SpaceNumber::new(to),
        }],
        ..Numbering::default()
    };
    // A number a space here holds is not taken, and a stale answer leaves
    // the proposals of the space that holds the number now where they are.
    for (from, to) in [(1, 2), (2, 5), (1, 4)] {
        let numbering = moving(from, to);
        manager.hub.take_numbering(&*manager, numbering).await?;
    }
    let reserved = (manager.store).read(|tx| super::super::HubRecords.reserved_numbers(tx));
    assert_eq!(reserved.await?, [SpaceNumber::new(4)]);
    let notifications = manager.notifications.list(false, 50).await?;
    let notices: Vec<_> = (notifications.iter())
        .filter(|notification| notification.kind == AlertKind::SpaceRenumbered)
        .map(|notification| notification.message.as_str())
        .collect();
    assert!(
        matches!(notices[..], [notice] if notice.contains("s4/apN") && notice.contains("not s1/apN")),
        "{notices:?}"
    );
    Ok(())
}

/// The spaces `report` lists, each with its number.
fn listed_in(report: Report) -> impl Iterator<Item = (SpaceId, SpaceNumber)> {
    let (Report::Whole(summaries)
    | Report::Changes {
        changed: summaries, ..
    }) = report;
    (summaries.into_iter()).map(|summary| (summary.id, summary.number))
}

/// The numbers a stand-in for the hub answers `report` with: 100 above its
/// own for each space numbered below 100, as the hub renumbers a space
/// whose number another machine's space held first.
fn above_100(report: Report) -> Numbering {
    let renumbered = listed_in(report)
        .filter(|(_, number)| number.get() < 100)
        .map(|(space, number)| Renumbering {
            space,
            number: SpaceNumber::new(number.get() + 100),
        })
        .collect();
    Numbering {
        renumbered,
        ..Numbering::default()
    }
}

/// Join `manager`'s daemon to a stand-in for the hub that answers each
/// report with the numbers `answer` gives. The link lasts as long as the
/// returned [`Linked`].
async fn join_renumbering_hub(
    manager: &Manager,
    (member, answer): (&str, impl Fn(Report) -> Numbering + Send + Sync + 'static),
) -> Linked {
    let answer = move |call| match call {
        Call::Report { report, .. } => Reply::Reported(answer(report)),
        Call::Directory => Reply::Directory(Default::default()),
        Call::ClaimRestored { .. } | Call::Claim { .. } => Reply::Claimed {
            number: None,
            notice_floor: 0,
        },
        _ => Reply::Left,
    };
    join_stand_in(&manager.hub, member, answer).await
}

/// Report `manager`'s spaces over `link` until the returned task is
/// aborted.
fn report_over(manager: &Arc<Manager>, link: &Linked) -> JoinHandle<()> {
    let (manager, calls) = (manager.clone(), link.opener.clone());
    tokio::spawn(async move { keep_reporting(&manager.hub, &*manager, &calls).await })
}

/// [`report_over`] from when a space of `manager` is open again, so the hub's
/// answer comes after a restore or import read the number it recorded.
fn report_once_reopened(manager: &Arc<Manager>, link: &Linked) -> JoinHandle<Result<()>> {
    let (manager, calls) = (manager.clone(), link.opener.clone());
    tokio::spawn(async move {
        let mut committed = manager.store.watch_log();
        while !reopened_one(&manager).await? {
            committed.changed().await?;
        }
        keep_reporting(&manager.hub, &*manager, &calls).await;
        Ok(())
    })
}

async fn reopened_one(manager: &Manager) -> Result<bool> {
    let events = manager.space_events(None, 100).await?;
    Ok(events.iter().any(|event| {
        matches!(event, EventItem::Event(event) if event.details.kind() == EventKind::Restored)
    }))
}

#[tokio::test]
async fn a_start_that_waits_on_a_space_answers_with_the_number_the_hub_gives_it() {
    let (root, manager) = test_support::manager().await;
    configure(
        &manager,
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    )
    .await;
    let repo = register(&manager, &root, "repo").await;
    let blocker = create(&manager, &repo, "blocker").await;
    let link = join_renumbering_hub(&manager, ("desk", above_100)).await;
    let reporting = report_over(&manager, &link);

    let launch = Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        branch: Some("waiting".into()),
        agent: Some("claude".into()),
        blockers: vec![blocker.id.to_string()],
        ..Launch::default()
    };
    let launched = (manager.spaces)
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();
    let listed = manager.hub.listed(&launched.space.id).await;
    reporting.abort();

    assert!(listed, "the stand-in took a report of the space");
    assert_kept(&manager, &launched.space).await.unwrap();
}

/// Asserts that `answered` has the number recorded here, which the stand-in
/// gave through [`above_100`].
async fn assert_kept(manager: &Manager, answered: &Space) -> Result<()> {
    let selector = SpaceSelector::id(&answered.id);
    let kept = manager.spaces.space(&selector).await?.number;
    assert_eq!(answered.number, kept);
    assert!(kept.get() > 100, "the hub renumbered it, to {kept:?}");
    Ok(())
}

#[tokio::test]
async fn a_restore_answers_with_the_number_the_hub_gives_the_space() -> Result<()> {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let space = create(&manager, &repo, "space").await;
    let selector = SpaceSelector::id(&space.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await?;
    let link = join_renumbering_hub(&manager, ("desk", above_100)).await;
    let reporting = report_once_reopened(&manager, &link);

    let restored = (manager.spaces)
        .restore_space(&*manager, &selector, None, Caller::root())
        .await?;
    reporting.abort();

    assert_eq!(restored.space.id, space.id);
    assert_kept(&manager, &restored.space).await
}

#[tokio::test]
async fn a_restore_waits_for_a_report_read_since_the_space_reopened() -> Result<()> {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let removed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answer = {
        let removed = removed.clone();
        move |report| match removed.load(std::sync::atomic::Ordering::SeqCst) {
            true => above_100(report),
            false => Numbering::default(),
        }
    };
    let link = join_renumbering_hub(&manager, ("desk", answer)).await;
    let reporting = report_over(&manager, &link);
    let space = create(&manager, &repo, "space").await;
    let listed = manager.hub.listed(&space.id).await;
    reporting.abort();
    let selector = SpaceSelector::id(&space.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await?;
    removed.store(true, std::sync::atomic::Ordering::SeqCst);
    let reporting = report_once_reopened(&manager, &link);

    let restored = (manager.spaces)
        .restore_space(&*manager, &selector, None, Caller::root())
        .await?;
    reporting.abort();

    assert!(listed, "the hub took a report from before the removal");
    assert_kept(&manager, &restored.space).await
}

#[tokio::test]
async fn a_forwarded_restore_leaves_the_wait_for_its_number_to_its_answer() -> Result<()> {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let chat = test_support::recorded_chat(
        &manager,
        "chat",
        "chat",
        Some(&repo),
        None,
        Default::default(),
    )
    .await;
    let selector = SpaceSelector::id(&chat.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await?;
    // Nothing reports over the link, so a wait for the number runs out.
    let _link = join_renumbering_hub(&manager, ("desk", above_100)).await;

    let restore = Operation::Removal(RemovalMethod::RestoreSpace {
        space: selector,
        parent: None,
    });
    let server = crate::daemon::tests::server(manager.clone());
    let vouch = manager.hub.hold_vouch(Vouched::User);
    let handled = requests::handle(&server, restore, Caller::root(), Some(&vouch.token));
    let without_a_wait = std::time::Duration::from_secs(15);
    let answered = guard_within(without_a_wait, "the restore", handled).await?;

    let Answer::Body(Body::RestoredSpace(restored)) = answered else {
        anyhow::bail!("the restore answered without the space");
    };
    assert_eq!(restored.space.id, chat.id);
    Ok(())
}

#[tokio::test]
async fn an_import_answers_with_the_number_the_hub_gives_the_space() -> Result<()> {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let space = create(&manager, &repo, "space").await;
    let file = root.path().join("space.shoal");
    (manager.spaces)
        .copy_space(
            &*manager,
            &SpaceSelector::id(&space.id),
            None,
            file.clone(),
            &Carrying::Subtree,
        )
        .await?;
    let link = join_renumbering_hub(&manager, ("desk", above_100)).await;
    let reporting = report_once_reopened(&manager, &link);

    let package = std::fs::read(&file)?;
    let imported = test_support::import_file(&manager, Some(&repo), &package).await?;
    reporting.abort();

    assert_kept(&manager, &imported.restored.space).await
}

#[tokio::test]
async fn a_space_the_hub_renumbered_before_its_start_answers_keeps_the_new_number() -> Result<()> {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let first_reported = Arc::new(Mutex::new(HashMap::new()));
    let answer = {
        let first_reported = first_reported.clone();
        move |report: Report| {
            let mut first = first_reported.lock().unwrap();
            for (space, number) in listed_in(report.clone()) {
                first.entry(space).or_insert(number);
            }
            above_100(report)
        }
    };
    let link = join_renumbering_hub(&manager, ("desk", answer)).await;
    let reporting = report_over(&manager, &link);
    let space = create(&manager, &repo, "space").await;
    manager.hub.listed(&space.id).await;
    let recorded = (first_reported.lock().unwrap().get(&space.id).copied())
        .context("the stand-in took no report of the space")?;

    let kept = (manager.hub)
        .kept_number(&*manager, &space.id, recorded)
        .await?;
    reporting.abort();

    assert_eq!(kept.get(), recorded.get() + 100);
    Ok(())
}

#[tokio::test]
async fn a_space_numbered_before_the_first_answer_keeps_the_number_the_hub_gives_it() {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let link = join_renumbering_hub(&manager, ("desk", above_100)).await;
    let space = create(&manager, &repo, "space").await;
    let reporting = report_over(&manager, &link);

    let kept = (manager.hub)
        .kept_number(&*manager, &space.id, space.number)
        .await
        .unwrap();
    reporting.abort();

    assert_eq!(kept.get(), space.number.get() + 100);
}

#[tokio::test]
async fn a_space_whose_new_number_a_space_here_holds_waits_for_another() {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let space = create(&manager, &repo, "space").await;
    let holder = create(&manager, &repo, "holder").await;
    // The hub repeats the space's new number in each answer, as it keeps
    // it for the space: the number the holder took here, in more answers
    // than one wait for a report sees, then 101.
    let answers = std::sync::atomic::AtomicUsize::new(0);
    let (id, taken) = (space.id.clone(), holder.number);
    let answer = move |_: Report| {
        let answered = answers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let number = if answered < 3 {
            taken
        } else {
            SpaceNumber::new(101)
        };
        Numbering {
            renumbered: vec![Renumbering {
                space: id.clone(),
                number,
            }],
            ..Numbering::default()
        }
    };
    let link = join_renumbering_hub(&manager, ("desk", answer)).await;
    let reporting = report_over(&manager, &link);

    let kept = (manager.hub)
        .kept_number(&*manager, &space.id, space.number)
        .await
        .unwrap();
    reporting.abort();

    assert_eq!(kept.get(), 101);
}

#[tokio::test]
async fn a_space_another_hub_settled_waits_for_the_hub_it_reports_to_now() {
    let (root, manager) = test_support::manager().await;
    let repo = register(&manager, &root, "repo").await;
    let keeping = join_renumbering_hub(&manager, ("desk", |_| Numbering::default())).await;
    let reporting = report_over(&manager, &keeping);
    let space = create(&manager, &repo, "space").await;
    let listed = manager.hub.listed(&space.id).await;
    reporting.abort();
    drop(keeping);
    let renumbering = join_renumbering_hub(&manager, ("laptop", above_100)).await;
    let reporting = report_over(&manager, &renumbering);

    let kept = (manager.hub)
        .kept_number(&*manager, &space.id, space.number)
        .await
        .unwrap();
    reporting.abort();

    assert!(listed, "the first hub took a report of the space");
    assert_eq!(kept.get(), space.number.get() + 100);
}
