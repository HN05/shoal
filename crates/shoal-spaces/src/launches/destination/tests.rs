use shoal_protocol::hub::directory::{Listed, RepositoryOrigin};
use shoal_protocol::launches::Launch;

use shoal_protocol::model::WorktreeSelector;

use super::{Destination, Machine, needs_here, reopens};
use crate::scope::Caller;
use crate::stand_in::machines::{Desk, DeskOnline};
use crate::stand_in::{CONFIG, Fixture, repository};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

#[test]
fn a_start_needs_the_caller_s_machine_for_what_only_it_has() {
    let process = Caller::of_space("s1".into());
    let needing = [
        Launch {
            needs_this_machine: true,
            ..Launch::default()
        },
        Launch {
            path: Some("/tmp/tree".into()),
            ..Launch::default()
        },
        Launch {
            base: Some("3".into()),
            ..Launch::default()
        },
    ];
    for launch in needing {
        assert!(needs_here(&launch, Caller::root()).is_some(), "{launch:#?}");
    }
    let here = Launch {
        here: true,
        ..Launch::default()
    };
    // The user's terminal attaches to an agent on any machine, which a
    // space's process cannot.
    assert_eq!(needs_here(&here, Caller::root()), None);
    assert_eq!(needs_here(&here, &process), Some("--here"));
}

#[test]
fn a_copy_a_fork_and_blockers_need_no_machine_of_their_own() {
    let launch = Launch {
        fork: Some("session".into()),
        blockers: vec!["7".into()],
        ..Launch::default()
    };
    assert_eq!(needs_here(&launch, Caller::root()), None);
    // A ref, unlike a space, is carried to the machine the start goes to.
    let on_ref = Launch {
        base: Some("origin/topic".into()),
        ..Launch::default()
    };
    assert_eq!(needs_here(&on_ref, Caller::root()), None);
}

fn listed(key: &shoal_protocol::repository::OriginKey, branch: &str, issues: &[&str]) -> Listed {
    let assigned: Vec<_> = (issues.iter())
        .map(|url| serde_json::json!({"url": url, "role": "assigned"}))
        .collect();
    serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        "id": "s9",
        "number": 9,
        "name": "work",
        "repository": RepositoryOrigin {
            origin: Some(key.clone()),
            url: None,
            name: "app".to_owned(),
        },
        "status": "inactive",
        "items": assigned,
        "worktree": {"branch": branch},
    }))
    .expect("listed")
}

#[test]
fn a_start_reopens_another_machine_s_workspace_on_its_branch_or_issue() {
    let origin = "https://forge.test/team/app.git";
    let key = shoal_protocol::repository::OriginKey::of(origin);
    let issue = "https://forge.test/team/app/issues/12";
    let space = listed(&key, "topic", &[issue]);
    assert!(reopens(&space, &key, Some("topic"), None));
    assert!(reopens(&space, &key, None, Some(12)));
    assert!(!reopens(&space, &key, Some("topic/child"), Some(13)));
    assert!(!reopens(&space, &key, Some("fresh"), Some(12)));
    let other = shoal_protocol::repository::OriginKey::of("https://forge.test/team/lib.git");
    assert!(!reopens(&space, &other, Some("topic"), Some(12)));
}

#[test]
fn a_branch_link_names_the_branch_a_start_reopens() {
    let link = "https://github.com/team/app/tree/topic";
    let launch = Launch {
        target: Some(link.parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(super::named_branch(&launch).as_deref(), Some("topic"));
    let named = Launch {
        branch: Some("fresh".into()),
        ..launch
    };
    assert_eq!(super::named_branch(&named).as_deref(), Some("fresh"));
}

#[tokio::test]
async fn a_start_whose_machine_is_fixed_leaves_its_worktrees_to_that_machine() {
    let manager = Fixture::supplying(CONFIG, |daemon| {
        daemon.alone();
        daemon.machines = Box::new(Desk);
    })
    .await;
    // No machine can be asked for it.
    let unknown = WorktreeSelector::Number(99.into());
    let launch = Launch {
        write: Some(unknown),
        ..Launch::default()
    };
    let open = (manager.spaces).launch_destination(&*manager, &launch, Caller::root());
    assert!(open.await.is_err(), "{launch:?}");
    let fixed = Launch {
        needs_this_machine: true,
        ..launch
    };
    let destination = (manager.spaces)
        .launch_destination(&*manager, &fixed, Caller::root())
        .await
        .unwrap();
    assert!(matches!(destination, Destination::Fixed(Machine::Here)));
}

#[tokio::test]
async fn the_worktrees_a_start_reads_leave_its_machine_open() {
    let manager = Fixture::supplying(CONFIG, |daemon| {
        daemon.alone();
        daemon.machines = Box::new(Desk);
    })
    .await;
    // The machine the start goes to checks the access, through its replica.
    let launch = Launch {
        read_worktrees: vec![WorktreeSelector::Number(99.into())],
        ..Launch::default()
    };

    let destination = (manager.spaces)
        .launch_destination(&*manager, &launch, Caller::root())
        .await
        .unwrap();

    assert!(
        matches!(destination, Destination::Placed),
        "{destination:?}"
    );
}

/// Where a start that reads the workspace `fix`, a replica of the machine
/// `desk`, goes.
async fn reading_a_replica(machines: fn() -> Box<dyn crate::daemon::Machines>) -> Destination {
    let manager = Fixture::supplying(CONFIG, move |daemon| {
        daemon.alone();
        daemon.machines = machines();
    })
    .await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = (manager.register_repository(checkout.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let fix = (manager.create_workspace(&repo.id, "fix".into(), None, None, None))
        .await
        .unwrap();
    Desk::replica(&manager, &fix.repository.worktree.id).await;
    let launch = Launch {
        read_worktrees: vec![WorktreeSelector::Id(fix.repository.worktree.id.clone())],
        ..Launch::default()
    };
    (manager.spaces)
        .launch_destination(&*manager, &launch, Caller::root())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_start_that_reads_a_replica_stays_with_it_only_while_its_home_is_offline() {
    let offline = reading_a_replica(|| Box::new(Desk)).await;
    let connected = reading_a_replica(|| Box::new(DeskOnline)).await;

    assert!(
        matches!(offline, Destination::Fixed(Machine::Here)),
        "{offline:?}"
    );
    assert!(matches!(connected, Destination::Placed), "{connected:?}");
}

#[tokio::test]
async fn a_start_that_reads_a_space_on_a_machine_not_connected_is_refused_before_it_is_placed() {
    let manager = Fixture::supplying(CONFIG, |daemon| {
        daemon.alone();
        daemon.machines = Box::new(Desk);
        daemon.hub = Box::new(crate::stand_in::hub::ListedOn(Desk::member()));
    })
    .await;
    let launch = Launch {
        reads: vec![SpaceSelector::id(&SpaceId::from("s9".to_owned()))],
        ..Launch::default()
    };

    let refused = (manager.spaces)
        .launch_destination(&*manager, &launch, Caller::root())
        .await
        .unwrap_err();

    let message = format!("{refused:#}");
    assert!(
        message.contains("that --read names runs on machine desk, which is not connected"),
        "{message}"
    );
    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(reason, Some(crate::refusal::Reason::DroppedOut));
}
