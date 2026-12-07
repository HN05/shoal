use std::{collections::BTreeMap, sync::Mutex};

use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    processes::Identity,
    sessions::{HostName, PlaceWatch},
    space_names::SpaceSelector,
};

use crate::{process::identity, stand_in::Fixture};

/// The identity of a process that has exited. `cat` lives until its stdin
/// closes, after its identity is read.
fn exited_process() -> Result<Identity> {
    let mut child = std::process::Command::new("cat")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()?;
    let captured = identity::capture(child.id());
    drop(child.stdin.take());
    child.wait()?;
    captured?.context("identify the living child")
}

fn this_process() -> Identity {
    identity::capture(std::process::id()).unwrap().unwrap()
}

fn watch(place: &str, watcher: Identity) -> PlaceWatch {
    PlaceWatch {
        host: HostName::Rex,
        server: String::new(),
        place: place.into(),
        instance: Some("instance".into()),
        kept_at: Some("head".into()),
        env: BTreeMap::from([("REX_SERVER".into(), "remote:7000".into())]),
        watcher,
    }
}

/// The watches `fixture`'s agents start watchers for, each started as
/// this running process.
async fn restarted(fixture: &Fixture) -> Result<Vec<(SpaceId, PlaceWatch)>> {
    let started = Mutex::new(Vec::new());
    (fixture.agents)
        .restart_missing_watchers(|workspace, watch| {
            started
                .lock()
                .unwrap()
                .push((workspace.clone(), watch.clone()));
            Ok(this_process())
        })
        .await?;
    Ok(started.into_inner().unwrap())
}

#[tokio::test]
async fn a_gone_watcher_restarts_with_what_it_recorded() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    let selector = SpaceSelector::id(&workspace);
    let gone = watch("block:gone", exited_process()?);
    let running = watch("block:running", this_process());
    for watch in [&gone, &running] {
        (fixture.agents)
            .watch_place(&*fixture.daemon, &selector, watch.clone())
            .await?;
    }
    assert_eq!(restarted(&fixture).await?, vec![(workspace, gone)]);
    Ok(())
}

#[tokio::test]
async fn an_earlier_watchers_end_keeps_the_later_ones_record() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    let selector = SpaceSelector::id(&workspace);
    let earlier = exited_process()?;
    let later = PlaceWatch {
        env: BTreeMap::new(),
        ..watch("block:1", exited_process()?)
    };
    (fixture.agents)
        .watch_place(
            &*fixture.daemon,
            &selector,
            watch("block:1", earlier.clone()),
        )
        .await?;
    (fixture.agents)
        .watch_place(&*fixture.daemon, &selector, later.clone())
        .await?;
    (fixture.agents)
        .unwatch_place(
            workspace.clone(),
            HostName::Rex,
            String::new(),
            "block:1".into(),
            earlier,
        )
        .await?;
    assert_eq!(restarted(&fixture).await?, vec![(workspace, later)]);
    Ok(())
}

#[tokio::test]
async fn a_watchers_end_forgets_its_record() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    let ended = watch("block:1", exited_process()?);
    (fixture.agents)
        .watch_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace),
            ended.clone(),
        )
        .await?;
    (fixture.agents)
        .unwatch_place(
            workspace,
            HostName::Rex,
            String::new(),
            "block:1".into(),
            ended.watcher,
        )
        .await?;
    assert_eq!(restarted(&fixture).await?, vec![]);
    Ok(())
}

#[tokio::test]
async fn a_restarted_watcher_that_never_records_itself_starts_no_other() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    let gone = watch("block:1", exited_process()?);
    (fixture.agents)
        .watch_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace),
            gone.clone(),
        )
        .await?;
    assert_eq!(restarted(&fixture).await?, vec![(workspace, gone)]);
    // The daemon refused the replacement's own record, which still runs.
    assert_eq!(restarted(&fixture).await?, vec![]);
    Ok(())
}

#[tokio::test]
async fn a_removed_workspace_restarts_no_watcher() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    (fixture.agents)
        .watch_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace),
            watch("block:1", exited_process()?),
        )
        .await?;
    fixture.remove(&workspace).await;
    assert_eq!(restarted(&fixture).await?, vec![]);
    Ok(())
}

#[tokio::test]
async fn equal_place_ids_on_two_servers_keep_a_record_each() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    let selector = SpaceSelector::id(&workspace);
    let on = |server: &str| PlaceWatch {
        host: HostName::Tmux,
        server: server.into(),
        ..watch("%0", exited_process().unwrap())
    };
    let (default, other) = (on("/tmp/tmux-1000/default"), on("/tmp/tmux-1000/other"));
    for watch in [&default, &other] {
        (fixture.agents)
            .watch_place(&*fixture.daemon, &selector, watch.clone())
            .await?;
    }
    assert_eq!(
        restarted(&fixture).await?,
        vec![(workspace.clone(), default), (workspace, other)]
    );
    Ok(())
}

#[tokio::test]
async fn a_replaced_watcher_keeps_what_its_record_holds_now() -> Result<()> {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await.id;
    let gone = exited_process()?;
    let read = watch("place", gone.clone());
    // The record changed after the sweep read it.
    let changed = PlaceWatch {
        kept_at: None,
        ..read.clone()
    };
    let started = this_process();
    let (id, replacement) = (workspace.clone(), started.clone());
    let kept = (fixture.agents.store)
        .write(move |tx| {
            super::record(tx, &id, &changed);
            super::replace_watcher(tx, &id, &read, &replacement);
            Ok(super::watches(&tx.state()))
        })
        .await?;

    let watcher = Identity {
        unique: None,
        ..started
    };
    let expected = PlaceWatch {
        kept_at: None,
        watcher,
        ..watch("place", gone)
    };
    assert_eq!(kept, [(workspace, expected)]);
    Ok(())
}
