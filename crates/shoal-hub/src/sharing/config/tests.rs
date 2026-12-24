use anyhow::Context as _;
use shoal_core::test_support::stalls::guard;
use shoal_core::{config::Config, test_support::write_beside_global_config};
use shoal_ids::member_ids::MemberId;

use shoal_protocol::hub::sharing;

use super::*;
use crate::{
    sharing::{To, copies},
    stand_in::{self, StandIn},
};

async fn hub(root: &tempfile::TempDir) -> (Arc<crate::Hub>, Arc<dyn Daemon>) {
    let hub = stand_in::hub(root, Config::default()).await;
    (hub, Arc::new(StandIn::default().reloading()))
}

fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn edit(key: FileName, text: Option<&str>) -> Edit<SharedFiles> {
    sharing::Edit {
        key,
        value: text.map(Into::into),
    }
}

fn copy(key: FileName, text: Option<&str>, revision: i64) -> Copy<SharedFiles> {
    sharing::Copy {
        key,
        value: text.map(Into::into),
        revision,
    }
}

async fn hub_copies(hub: &crate::Hub) -> Vec<Copy<SharedFiles>> {
    copies::list::<SharedFiles>(&hub.store.state()).unwrap()
}

async fn alerts_of(hub: &crate::Hub, kind: AlertKind) -> Vec<String> {
    let alerts = hub.notifications.list(false, 100).await.unwrap();
    (alerts.into_iter())
        .filter(|alert| alert.kind == kind)
        .map(|alert| alert.message)
        .collect()
}

fn read(hub: &crate::Hub, file: &str) -> Option<String> {
    let path = Config::path(&hub.paths).with_file_name(file);
    shoal_core::fsutil::read_optional(&path).unwrap()
}

#[tokio::test]
async fn the_hub_keeps_the_last_edit_of_each_file_that_changes_it() {
    let root = tempfile::tempdir().unwrap();
    let (hub, daemon) = hub(&root).await;
    let (desk, laptop) = (member("desk"), member("laptop"));
    let review = FileName::Mode("review".into());
    let edits = [
        (&desk, edit(FileName::Config, Some("a"))),
        (&desk, edit(review.clone(), Some("m"))),
        (&laptop, edit(FileName::Config, Some("b"))),
        (&desk, edit(FileName::Config, Some("b"))),
        (&laptop, edit(review.clone(), None)),
    ];
    let mut copies = Vec::new();
    for (from, edit) in edits {
        copies = hub
            .take_shared_edits::<SharedFiles>(&daemon, from, vec![edit])
            .await
            .unwrap();
    }
    assert_eq!(
        copies,
        [copy(review, None, 4), copy(FileName::Config, Some("b"), 3),]
    );
}

#[tokio::test]
async fn a_copy_that_replaces_an_unsent_edit_keeps_it_as_a_backup_once() {
    let root = tempfile::tempdir().unwrap();
    let (hub, daemon) = hub(&root).await;
    write_beside_global_config(&hub.paths, "shared/config.toml", "local\n");
    let take = |copies| hub.take_sent_copies::<SharedFiles>(&daemon, true, copies);
    take(vec![copy(FileName::Config, Some("hub\n"), 1)])
        .await
        .unwrap();
    assert_eq!(read(&hub, "shared/config.toml").as_deref(), Some("hub\n"));
    assert_eq!(
        read(&hub, "shared/config.toml.backup").as_deref(),
        Some("local\n")
    );
    let [kept] = alerts_of(&hub, AlertKind::SharedFileKept)
        .await
        .try_into()
        .unwrap();
    assert!(kept.contains("shared/config.toml.backup"), "{kept}");
    take(vec![copy(FileName::Config, Some("later\n"), 3)])
        .await
        .unwrap();
    take(vec![copy(FileName::Config, Some("older\n"), 2)])
        .await
        .unwrap();
    assert_eq!(read(&hub, "shared/config.toml").as_deref(), Some("later\n"));
    assert_eq!(
        read(&hub, "shared/config.toml.backup").as_deref(),
        Some("local\n")
    );
    assert_eq!(alerts_of(&hub, AlertKind::SharedFileKept).await.len(), 1);
    let own = To::Own(hub.own_member().await.unwrap());
    hub.share_round::<SharedFiles>(&daemon, &own, true)
        .await
        .unwrap();
    assert_eq!(hub_copies(&hub).await, []);
}

#[tokio::test]
async fn invalid_shared_edits_and_fixes_reach_another_machine_unchanged() -> anyhow::Result<()> {
    let source_root = tempfile::tempdir()?;
    let target_root = tempfile::tempdir()?;
    let (source, source_daemon) = hub(&source_root).await;
    let (target, target_daemon) = hub(&target_root).await;
    let own = To::Own(source.own_member().await?);
    for text in [
        "cleanup = 'often'\n# keep this comment\n",
        "[cleanup.auto]\nidle_minutes = 30\n",
    ] {
        write_beside_global_config(&source.paths, "shared/config.toml", text);
        source
            .share_round::<SharedFiles>(&source_daemon, &own, true)
            .await?;
        let copies = hub_copies(&source).await;
        let copy = copies.first().context("no shared copy")?;
        assert_eq!(copy.value.as_deref(), Some(text));
        target
            .take_sent_copies::<SharedFiles>(&target_daemon, true, copies)
            .await?;
        assert_eq!(read(&target, "shared/config.toml").as_deref(), Some(text));
        assert_eq!(read(&source, "shared/config.toml").as_deref(), Some(text));
    }
    Ok(())
}

#[tokio::test]
async fn a_machine_reads_the_hub_s_copies_before_it_sends_a_file_the_hub_never_had() {
    let root = tempfile::tempdir().unwrap();
    let (hub, daemon) = hub(&root).await;
    let own = To::Own(hub.own_member().await.unwrap());
    let valid = "[cleanup.auto]\nidle_minutes = 30\n";
    write_beside_global_config(&hub.paths, "shared/config.toml", valid);
    hub.share_round::<SharedFiles>(&daemon, &own, false)
        .await
        .unwrap();
    assert_eq!(hub_copies(&hub).await, []);
    hub.share_round::<SharedFiles>(&daemon, &own, true)
        .await
        .unwrap();
    assert_eq!(
        hub_copies(&hub).await,
        [copy(FileName::Config, Some(valid), 1)]
    );
}

#[tokio::test]
async fn a_copy_the_machine_could_not_take_comes_again_on_its_next_round() {
    let root = tempfile::tempdir().unwrap();
    let (hub, daemon) = hub(&root).await;
    let own = To::Own(hub.own_member().await.unwrap());
    let review = FileName::Mode("review".into());
    let sent = vec![edit(review.clone(), Some("Review it.\n"))];
    let copies = (hub.store)
        .write(move |tx| copies::record::<SharedFiles>(tx, sent))
        .await
        .unwrap();
    let path = Shared::file(&hub.paths, &review);
    std::fs::create_dir_all(&path).unwrap();
    let taken = hub
        .take_sent_copies::<SharedFiles>(&daemon, true, copies)
        .await;
    assert!(taken.is_err());
    std::fs::remove_dir(&path).unwrap();
    hub.share_round::<SharedFiles>(&daemon, &own, true)
        .await
        .unwrap();
    assert_eq!(
        read(&hub, "shared/modes/review.md").as_deref(),
        Some("Review it.\n")
    );
}

#[tokio::test]
async fn a_copy_the_hub_sends_waits_for_the_round_under_way() {
    let root = tempfile::tempdir().unwrap();
    let (hub, daemon) = hub(&root).await;
    let round = hub.hold_rounds::<SharedFiles>().await.unwrap();

    let copies = vec![copy(FileName::Config, Some("hub\n"), 1)];
    let mut taking = std::pin::pin!(hub.take_sent_copies::<SharedFiles>(&daemon, true, copies));
    tokio::select! {
        taken = &mut taking => panic!("took a copy during a round: {taken:?}"),
        () = hub.claims.refused.notified() => {}
    }
    assert_eq!(read(&hub, "shared/config.toml"), None);
    round.release().await.unwrap();
    let taken = guard("the config's take", taking).await;

    taken.unwrap();
    assert_eq!(read(&hub, "shared/config.toml").as_deref(), Some("hub\n"));
}

#[tokio::test]
async fn a_rex_copy_writes_shared_rex_lua_and_keeps_the_machine_s_own() {
    let root = tempfile::tempdir().unwrap();
    let (hub, daemon) = hub(&root).await;
    write_beside_global_config(&hub.paths, "rex.lua", "-- This machine's.\n");
    let shared = "rex.bind('cmd+d', 'pane.split')\n";
    let sent = vec![edit(FileName::Rex, Some(shared))];
    let copies = (hub.store)
        .write(move |tx| copies::record::<SharedFiles>(tx, sent))
        .await
        .unwrap();
    hub.take_sent_copies::<SharedFiles>(&daemon, true, copies)
        .await
        .unwrap();
    assert_eq!(read(&hub, "shared/rex.lua").as_deref(), Some(shared));
    assert_eq!(
        read(&hub, "rex.lua").as_deref(),
        Some("-- This machine's.\n")
    );
}
