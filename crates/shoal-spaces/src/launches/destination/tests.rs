use shoal_protocol::hub::directory::{Listed, RepositoryOrigin};
use shoal_protocol::launches::Launch;

use shoal_protocol::model::WorktreeSelector;

use super::{Destination, Machine, needs_here, reopens};
use crate::scope::Caller;
use crate::stand_in::{CONFIG, Fixture, machines::Desk};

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
    let reads = Launch {
        read_worktrees: vec![unknown.clone()],
        ..Launch::default()
    };
    let writes = Launch {
        write: Some(unknown),
        ..Launch::default()
    };

    for launch in [reads, writes] {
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
}
