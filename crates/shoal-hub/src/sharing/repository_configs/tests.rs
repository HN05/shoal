use anyhow::Context as _;
use shoal_core::config::Config;
use shoal_protocol::hub::sharing;

use super::*;
use crate::{
    sharing::{To, copies},
    stand_in::{self, Registered, StandIn},
};
use shoal_protocol::repository::OriginKey;

const APP: &str = "https://example.test/team/app.git";
const OTHER: &str = "https://example.test/team/other.git";
const VALID: &str = "[setup]\ncommand = \"make\"\n";

async fn hub(
    root: &tempfile::TempDir,
    registered: Vec<Registered>,
) -> (Arc<crate::Hub>, Arc<StandIn>) {
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    let hub = stand_in::hub(root, config).await;
    (hub, Arc::new(StandIn::registering(registered)))
}

fn registered(
    id: &str,
    source: &str,
    shared_url: Option<&str>,
    local_config: Option<&str>,
) -> Registered {
    let repository = Repository {
        id: id.into(),
        number: 1.into(),
        path: format!("/repositories/{id}/.checkout").into(),
        source: source.into(),
        last_used: 0,
        name: Some(id.into()),
        workspaces_dir: format!("/repositories/{id}").into(),
        contribution: false,
        shared_url: shared_url.map(Into::into),
        origin: Some(source.into()),
    };
    let local_config = local_config.map(Into::into);
    Registered {
        repository,
        local_config,
    }
}

fn copy(url: &str, text: Option<&str>, revision: i64) -> Copy<SharedRepositoryConfigs> {
    sharing::Copy {
        key: OriginKey::of(url),
        value: text.map(Into::into),
        revision,
    }
}

fn repository_configs_of(daemon: &StandIn) -> Vec<(String, Option<String>)> {
    (daemon.registered().into_iter())
        .map(|r| (r.repository.id.to_string(), r.local_config))
        .collect()
}

async fn alerts_of(hub: &crate::Hub, kind: AlertKind) -> Vec<String> {
    let alerts = hub.notifications.list(false, 100).await.unwrap();
    (alerts.into_iter())
        .filter(|alert| alert.kind == kind)
        .map(|alert| alert.message)
        .collect()
}

async fn hub_copies(hub: &crate::Hub) -> Vec<Copy<SharedRepositoryConfigs>> {
    copies::list::<SharedRepositoryConfigs>(&hub.store.state()).unwrap()
}

#[tokio::test]
async fn config_reaches_the_hub_independently_of_clone_sharing() {
    let root = tempfile::tempdir().unwrap();
    let registrations = vec![
        registered("app", APP, Some(APP), Some(VALID)),
        registered("other", OTHER, None, Some("[setup]\n")),
    ];
    let (hub, daemon) = hub(&root, registrations).await;
    let daemon: Arc<dyn Daemon> = daemon;
    let own = To::Own(hub.own_member().await.unwrap());
    for knows in [false, true] {
        let round = hub.share_round::<SharedRepositoryConfigs>(&daemon, &own, knows);
        round.await.unwrap();
    }
    let copies = hub_copies(&hub).await;
    assert_eq!(copies[0].value.as_deref(), Some(VALID));
    assert_eq!(copies.len(), 2);
}

#[tokio::test]
async fn an_absent_registration_is_no_edit() {
    let root = tempfile::tempdir().unwrap();
    let registrations = vec![];
    let (hub, daemon) = hub(&root, registrations).await;
    let agreed =
        Agreed::<SharedRepositoryConfigs>::from([(OriginKey::of(APP), copy(APP, Some(VALID), 4))]);
    let items = repository_configs(&*daemon, &agreed, &BTreeSet::new())
        .await
        .unwrap();
    assert_eq!(
        items,
        Items::<SharedRepositoryConfigs>::from([(OriginKey::of(APP), VALID.to_owned())])
    );
    let removed =
        Agreed::<SharedRepositoryConfigs>::from([(OriginKey::of(APP), copy(APP, None, 5))]);
    assert_eq!(
        repository_configs(&*daemon, &removed, &BTreeSet::new())
            .await
            .unwrap(),
        Items::<SharedRepositoryConfigs>::new()
    );
    drop(hub);
}

#[tokio::test]
async fn a_copy_replaces_shared_registrations_files_and_is_agreed_on_for_other_origins() {
    let root = tempfile::tempdir().unwrap();
    let registrations = vec![
        registered("app", APP, Some(APP), Some("[setup]\n")),
        registered("other", OTHER, None, Some("[setup]\n")),
    ];
    let (hub, daemon) = hub(&root, registrations).await;
    let stand_in = daemon.clone();
    let daemon: Arc<dyn Daemon> = daemon;
    let copies = vec![copy(APP, Some(VALID), 2), copy(OTHER, Some(VALID), 3)];
    let take = hub.take_sent_copies::<SharedRepositoryConfigs>(&daemon, true, copies.clone());
    take.await.unwrap();
    assert_eq!(
        repository_configs_of(&stand_in),
        [
            ("app".into(), Some(VALID.into())),
            ("other".into(), Some(VALID.into()))
        ]
    );
    let [kept] = alerts_of(&hub, AlertKind::SharedFileKept)
        .await
        .try_into()
        .unwrap();
    assert!(
        kept.contains("/repositories/app/config.toml.backup"),
        "{kept}"
    );
    let key = hub.sharing_hub_key(&*daemon).await.unwrap().unwrap();
    let agreed = hub
        .agreed_copies::<SharedRepositoryConfigs>(&key)
        .await
        .unwrap();
    assert_eq!(agreed.into_values().collect::<Vec<_>>(), copies);
}

#[tokio::test]
async fn a_copy_one_registration_cannot_take_comes_again_without_holding_back_the_others() {
    let root = tempfile::tempdir().unwrap();
    let registrations = vec![
        registered("app", APP, Some(APP), None),
        registered("other", OTHER, Some(OTHER), Some("[setup]\n")),
    ];
    let (hub, daemon) = hub(&root, registrations).await;
    let stand_in = daemon.clone();
    let daemon: Arc<dyn Daemon> = daemon;
    let app = RepositoryId::from("app");
    stand_in.refuse_writes(&app, true);
    let edits = [APP, OTHER].map(|url| sharing::Edit {
        key: OriginKey::of(url),
        value: Some(VALID.to_owned()),
    });
    let edits = edits.to_vec();
    let copies = (hub.store)
        .write(move |tx| copies::record::<SharedRepositoryConfigs>(tx, edits))
        .await
        .unwrap();
    let take = hub.take_sent_copies::<SharedRepositoryConfigs>(&daemon, true, copies);
    take.await.unwrap();
    assert_eq!(
        repository_configs_of(&stand_in),
        [("app".into(), None), ("other".into(), Some(VALID.into()))]
    );
    assert_eq!(alerts_of(&hub, AlertKind::SharedFileKept).await.len(), 1);
    stand_in.refuse_writes(&app, false);
    let own = To::Own(hub.own_member().await.unwrap());
    let round = hub.share_round::<SharedRepositoryConfigs>(&daemon, &own, true);
    round.await.unwrap();
    assert_eq!(
        repository_configs_of(&stand_in)[0],
        ("app".into(), Some(VALID.into()))
    );
}

#[tokio::test]
async fn a_registration_that_comes_to_be_shared_takes_the_hub_s_copy() {
    let root = tempfile::tempdir().unwrap();
    let registrations = vec![
        registered("app", APP, None, Some("[setup]\n")),
        registered("fresh", OTHER, None, None),
    ];
    let (hub, daemon) = hub(&root, registrations).await;
    let stand_in = daemon.clone();
    let daemon: Arc<dyn Daemon> = daemon;
    let copies = vec![copy(APP, Some(VALID), 2), copy(OTHER, Some(VALID), 3)];
    let take = hub.take_sent_copies::<SharedRepositoryConfigs>(&daemon, true, copies);
    take.await.unwrap();
    for (id, url) in [("app", APP), ("fresh", OTHER)] {
        let id = RepositoryId::from(id);
        daemon
            .registrations()
            .share_repository_as(&id, Some(url.into()))
            .await
            .unwrap();
        (hub.shared_registration_joined(&*daemon, &id, &OriginKey::of(url))).await;
    }
    assert_eq!(
        repository_configs_of(&stand_in),
        [
            ("app".into(), Some(VALID.into())),
            ("fresh".into(), Some(VALID.into()))
        ]
    );
    let [kept] = alerts_of(&hub, AlertKind::SharedFileKept)
        .await
        .try_into()
        .unwrap();
    assert!(
        kept.contains("/repositories/app/config.toml.backup"),
        "{kept}"
    );
}

#[tokio::test]
async fn a_registration_shared_without_a_copy_goes_only_once_the_hub_s_copies_are_read() {
    let root = tempfile::tempdir().unwrap();
    let registrations = vec![registered("app", APP, None, Some(VALID))];
    let (hub, daemon) = hub(&root, registrations).await;
    let daemon: Arc<dyn Daemon> = daemon;
    let own = To::Own(hub.own_member().await.unwrap());
    let round = || hub.share_round::<SharedRepositoryConfigs>(&daemon, &own, true);
    let id = RepositoryId::from("app");
    daemon
        .registrations()
        .share_repository_as(&id, Some(APP.into()))
        .await
        .unwrap();
    (hub.shared_registration_joined(&*daemon, &id, &OriginKey::of(APP))).await;
    round().await.unwrap();
    assert_eq!(hub_copies(&hub).await, []);
    round().await.unwrap();
    assert_eq!(hub_copies(&hub).await, [copy(APP, Some(VALID), 1)]);
}

#[tokio::test]
async fn invalid_local_edits_and_fixes_reach_another_machine_unchanged() -> anyhow::Result<()> {
    let source_root = tempfile::tempdir()?;
    let target_root = tempfile::tempdir()?;
    let (source, source_daemon) =
        hub(&source_root, vec![registered("app", APP, Some(APP), None)]).await;
    let (target, target_daemon) =
        hub(&target_root, vec![registered("app", APP, Some(APP), None)]).await;
    let source_daemon: Arc<dyn Daemon> = source_daemon;
    let target_daemon: Arc<dyn Daemon> = target_daemon;
    let own = To::Own(source.own_member().await?);
    let id = RepositoryId::from("app");
    let mut previous = None;
    for text in ["cleanup = 'often'\n# original text\n", VALID] {
        source_daemon
            .registrations()
            .take_repository_config_copy(&id, previous, Some(text.into()), false)
            .await?;
        source
            .share_round::<SharedRepositoryConfigs>(&source_daemon, &own, true)
            .await?;
        let copies = hub_copies(&source).await;
        assert_eq!(
            copies
                .first()
                .context("no shared repository config")?
                .value
                .as_deref(),
            Some(text)
        );
        target
            .take_sent_copies::<SharedRepositoryConfigs>(&target_daemon, true, copies)
            .await?;
        assert_eq!(
            target_daemon
                .registrations()
                .shared_repository_config_text(&id)
                .await?
                .as_deref(),
            Some(text)
        );
        assert_eq!(
            source_daemon
                .registrations()
                .shared_repository_config_text(&id)
                .await?
                .as_deref(),
            Some(text)
        );
        previous = Some(text.into());
    }
    Ok(())
}
