use super::{Standing, stop_reason};

fn able() -> Standing<'static> {
    Standing {
        in_network: false,
        login: true,
        host: "forge.example",
        missing: None,
    }
}

#[test]
fn a_machine_outside_any_network_with_the_login_and_capabilities_drives() {
    assert_eq!(stop_reason(&able()), None);
}

#[test]
fn a_machine_in_a_network_drives_nothing_whatever_else_holds() {
    let unable = Standing {
        in_network: true,
        login: false,
        missing: Some("the forge cannot mark PRs merged".to_owned()),
        ..able()
    };
    for standing in [
        Standing {
            in_network: true,
            ..able()
        },
        unable,
    ] {
        let reason = stop_reason(&standing).unwrap();
        assert!(reason.contains("network"), "{reason}");
    }
}

#[test]
fn a_machine_without_the_users_login_names_the_host() {
    let standing = Standing {
        login: false,
        missing: Some("the forge cannot mark PRs merged".to_owned()),
        ..able()
    };
    let reason = stop_reason(&standing).unwrap();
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
    assert_eq!(stop_reason(&standing), Some(missing));
}
