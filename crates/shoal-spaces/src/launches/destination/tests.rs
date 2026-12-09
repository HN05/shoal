use shoal_protocol::hub::directory::{Listed, RepositoryOrigin};
use shoal_protocol::launches::{Launch, Setup};

use super::{needs_here, reopens};
use crate::scope::Caller;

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
            setup: Some(Setup::Repository),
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

fn listed(origin: &str, branch: &str, issues: &[&str]) -> Listed {
    let assigned: Vec<_> = (issues.iter())
        .map(|url| serde_json::json!({"url": url, "role": "assigned"}))
        .collect();
    serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "reported_at": 0,
        "id": "s9",
        "number": 9,
        "name": "work",
        "repository": RepositoryOrigin {
            origin: Some(origin.to_owned()),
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
    let key = shoal_protocol::repository::url_key(origin);
    let issue = "https://forge.test/team/app/issues/12";
    let space = listed(origin, "topic", &[issue]);
    assert!(reopens(&space, &key, Some("topic"), None));
    assert!(reopens(&space, &key, None, Some(12)));
    assert!(!reopens(&space, &key, Some("topic/child"), Some(13)));
    // A branch it names takes the place of its issue's workspace.
    assert!(!reopens(&space, &key, Some("fresh"), Some(12)));
    let other = shoal_protocol::repository::url_key("https://forge.test/team/lib.git");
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
