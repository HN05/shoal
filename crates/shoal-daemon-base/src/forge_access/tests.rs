use std::{sync::Arc, time::Duration};

use super::{Change, ForgeAccess};
use crate::{
    config::Config,
    config_state::ConfigState,
    forge::{
        backends::ForgeKind,
        items::{link::LinkKind, reference::ItemRef},
    },
    gates::Gates,
};

async fn access() -> (tempfile::TempDir, Arc<ForgeAccess>) {
    let temp = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        temp.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let config = Arc::new(ConfigState::new(Config::default(), Default::default()));
    let access = ForgeAccess::without_proxies(store, Arc::default(), config);
    (temp, Arc::new(access))
}

#[tokio::test]
async fn a_lookup_waiting_on_the_host_takes_the_answer_the_first_one_records() {
    let (_temp, access) = access().await;
    let host = "waiting.invalid";
    let gates: &Gates = &access.gates;
    let asking = gates.lock_forge_host(host).await;
    let gate = gates.forge_host_gate(host);
    let waiting = tokio::spawn({
        let access = access.clone();
        async move { access.host_type(host, "https").await }
    });
    // The asking lookup, this test and the waiting lookup.
    tokio::time::timeout(Duration::from_secs(60), async {
        while Arc::strong_count(&gate) < 3 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the second lookup reaches the host's gate");
    access
        .record_forge_host(host, ForgeKind::GitHub, "https")
        .await
        .unwrap();
    drop(asking);
    // Asking the host itself would fail: it does not resolve.
    assert_eq!(waiting.await.unwrap().unwrap(), ForgeKind::GitHub);
}

#[tokio::test]
async fn an_item_of_a_recorded_host_derives_its_siblings_on_the_recorded_forge() {
    let (_temp, access) = access().await;
    access
        .record_forge_host("ghe.recorded.example", ForgeKind::GitHub, "https")
        .await
        .unwrap();
    let issue: ItemRef = "https://ghe.recorded.example/team/repo/issues/7"
        .parse()
        .unwrap();
    let forge = access.item_forge(&issue).await.unwrap();
    let pull = ItemRef::numbered(&forge, LinkKind::Pr, 8).unwrap();
    assert_eq!(pull.url(), "https://ghe.recorded.example/team/repo/pull/8");
}

#[test]
fn a_change_names_the_host_and_both_forges() {
    let change = Change {
        from: ForgeKind::GitHub,
        to: ForgeKind::GitLab,
    };
    let message = change.message("ghe.example");
    for named in ["ghe.example", "gitlab", "github"] {
        assert!(message.contains(named), "{message}");
    }
}
