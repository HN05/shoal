use std::path::PathBuf;

use anyhow::anyhow;
use shoal_core::update::{Installation, way::Way};

use super::{Alerted, Failure, Situation, Taking, target};

fn install() -> Way {
    Way::Install(Installation::Binary(PathBuf::from("/bin/shoal")))
}

const STANDALONE: Situation = Situation {
    joined: false,
    hub: false,
    restarts: true,
    replaced: false,
};

#[test]
fn a_standalone_managed_daemon_installs_the_latest_release() {
    assert_eq!(
        target(install(), STANDALONE),
        Some(Taking::Install(Installation::Binary(PathBuf::from(
            "/bin/shoal"
        ))))
    );
}

#[test]
fn the_hub_rolls_the_latest_release_out_to_its_machines() {
    let hub = Situation {
        hub: true,
        ..STANDALONE
    };
    assert_eq!(target(install(), hub), Some(Taking::RollOut));
    let replaced = Situation {
        replaced: true,
        ..hub
    };
    assert_eq!(target(install(), replaced), None);
}

#[test]
fn a_joined_machine_leaves_the_latest_release_to_the_hub() {
    let joined = Situation {
        joined: true,
        ..STANDALONE
    };
    assert_eq!(target(install(), joined), None);
}

#[test]
fn a_foreground_daemon_installs_no_release() {
    let foreground = Situation {
        restarts: false,
        ..STANDALONE
    };
    assert_eq!(target(install(), foreground), None);
}

#[test]
fn a_daemon_waiting_to_restart_installs_no_release_again() {
    let replaced = Situation {
        replaced: true,
        ..STANDALONE
    };
    assert_eq!(target(install(), replaced), None);
}

#[test]
fn an_installation_shoal_does_not_update_installs_no_release() {
    assert_eq!(target(Way::Homebrew, STANDALONE), None);
    let manual = Way::Manual {
        why: "[machine] auto_update is off here",
    };
    assert_eq!(target(manual, STANDALONE), None);
}

#[test]
fn the_user_hears_once_of_failures_for_each_release() {
    let mut alerted = Alerted::default();
    let check = Failure::Check(anyhow!("offline"));
    assert!(alerted.first(check.release()));
    assert!(!alerted.first(check.release()));
    let install = |version: &str| Failure::Install {
        version: version.to_owned(),
        error: anyhow!("disk full"),
    };
    assert!(alerted.first(install("1.2.0").release()));
    assert!(!alerted.first(install("1.2.0").release()));
    assert!(alerted.first(install("1.3.0").release()));
}

#[test]
fn a_failed_install_names_its_release() {
    let failure = Failure::Install {
        version: "1.2.0".to_owned(),
        error: anyhow!("disk full"),
    };
    let message = failure.message();
    assert!(message.contains("release 1.2.0: disk full"), "{message}");
}
