use std::path::{Path, PathBuf};

use std::time::Duration;

use shoal_core::{
    config::Config,
    test_support::install_test_script,
    update::{Installation, Installed},
};

use crate::stand_in::{self, HANG};

use super::{Followed, RETRY, Way, homebrew_reaches, reads_state, way};

#[tokio::test(start_paused = true)]
async fn a_version_is_acted_on_again_only_while_it_is_not_installed() {
    let followed = Followed::default();
    assert!(followed.take("0.2.0"));
    assert!(!followed.take("0.2.0"));
    // Another version is acted on at once.
    assert!(followed.take("0.3.0"));
    tokio::time::advance(RETRY).await;
    assert!(followed.take("0.3.0"));
    followed.installed("0.3.0");
    tokio::time::advance(RETRY).await;
    assert!(!followed.take("0.3.0"));
}

#[test]
fn a_release_older_than_the_state_is_never_installed() {
    assert!(reads_state(shoal_store::SCHEMA_VERSION));
    assert!(!reads_state(shoal_store::SCHEMA_VERSION - 1));
}

#[test]
fn homebrew_never_reaches_a_release_older_than_this_one() {
    assert!(!homebrew_reaches("0.0.1"));
    assert!(homebrew_reaches(env!("CARGO_PKG_VERSION")));
    assert!(homebrew_reaches("999.0.0"));
}

#[test]
fn a_downloaded_release_build_following_the_hub_installs_its_version() {
    let downloaded = || Installed::Downloaded(Installation::Binary(PathBuf::from("/bin/shoal")));
    assert_eq!(
        way(true, false, downloaded()),
        Way::Install(Installation::Binary(PathBuf::from("/bin/shoal")))
    );
    assert!(matches!(
        way(false, false, downloaded()),
        Way::Manual { .. }
    ));
    assert!(matches!(way(true, true, downloaded()), Way::Manual { .. }));
}

#[test]
fn homebrew_installs_the_hubs_version_while_the_machine_follows_the_hub() {
    let homebrew = || Installed::of(Path::new("/opt/homebrew/Cellar/shoal/0.9.5/bin/shoal"));
    assert!(matches!(way(true, false, homebrew()), Way::Upgrade(_)));
    assert_eq!(way(false, false, homebrew()), Way::Homebrew);
    assert_eq!(way(true, true, homebrew()), Way::Homebrew);
}

#[tokio::test]
async fn a_restart_waits_for_homebrew_to_finish_the_upgrade() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let prefix = root.path().join("homebrew");
    let (started, finish) = (root.path().join("started"), root.path().join("finish"));
    install_test_script(
        prefix.join("bin/brew"),
        format!(
            "#!/bin/sh\ncase \"$1\" in\n info) echo '{{\"formulae\":[{{\"versions\":{{\"stable\":\"0.30.0\"}}}}]}}' ;;\n upgrade) touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done ;;\nesac\n",
            started.display(),
            finish.display()
        ),
    );
    let Installed::Homebrew(homebrew) =
        Installed::of(&prefix.join("Cellar/shoal/0.29.0/bin/shoal"))
    else {
        panic!("a keg in a Cellar is a Homebrew installation");
    };
    let upgrading = tokio::spawn({
        let hub = hub.clone();
        async move { hub.upgrade_to_hub_version(&homebrew, "0.30.0").await }
    });
    tokio::time::timeout(HANG, async {
        while !started.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("brew upgrade starts");
    assert!(
        hub.gates.try_quiesce().is_none(),
        "a restart went ahead of brew"
    );
    std::fs::write(&finish, "").unwrap();
    let left = tokio::time::timeout(HANG, upgrading)
        .await
        .expect("brew upgrade ends")
        .unwrap();
    assert!(hub.gates.try_quiesce().is_some());
    // The stand-in daemon runs in the foreground, so it is left to restart.
    assert!(left.is_some_and(|left| left.contains("restart it")));
}
