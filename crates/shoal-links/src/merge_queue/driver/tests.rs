use std::time::Duration;

use super::{Role, Standing, role};
use crate::merge_queue::rank::GRACE;

fn able() -> Standing<'static> {
    Standing {
        login: true,
        host: "forge.example",
        missing: None,
        alone_for: Duration::ZERO,
    }
}

#[test]
fn a_machine_with_the_login_and_capabilities_drives_whoever_else_may() {
    for alone_for in [Duration::ZERO, GRACE] {
        let standing = Standing {
            alone_for,
            ..able()
        };
        assert_eq!(role(&standing), Role::Drive);
    }
}

#[test]
fn a_machine_without_the_login_leaves_the_queue_to_others_for_a_grace_period() {
    // Before the hub's first news, after another machine's restart, or
    // while another machine is announced.
    for alone_for in [Duration::ZERO, GRACE - Duration::from_secs(1)] {
        let standing = Standing {
            login: false,
            alone_for,
            ..able()
        };
        assert_eq!(role(&standing), Role::LeaveToOthers);
    }
}

#[test]
fn once_no_machine_drives_for_a_grace_period_the_user_hears_which_host_lacks_a_login() {
    let standing = Standing {
        login: false,
        alone_for: GRACE,
        ..able()
    };
    let Role::Stop(reason) = role(&standing) else {
        panic!("a machine without the login drove");
    };
    assert!(
        reason.contains("login") && reason.contains("forge.example"),
        "{reason}"
    );
}

#[test]
fn a_forge_without_a_capability_the_queue_needs_says_which() {
    let missing = "the forge cannot mark PRs merged".to_owned();
    let standing = Standing {
        missing: Some(missing.clone()),
        ..able()
    };
    assert_eq!(role(&standing), Role::Stop(missing));
}
