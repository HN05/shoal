use crate::places::*;
use crate::stand_in::Fixture;
use anyhow::Context as _;
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_terminal::sessions::HostName;
use shoal_terminal::sessions::Origin;
use shoal_terminal::sessions::PlaceOwnership;
use std::sync::Arc;

/// Owned places as their records keep them, which take every part of their
/// shape.
pub(super) fn owned() -> Vec<StoredOwned> {
    let places = serde_json::json!([
        {"origin_host": "herdr", "server": "", "origin_place": "place-0", "space": "work", "origin": {
            "host": "herdr", "place": "place-0", "instance": "0:1", "data": {"bin_dir": "/usr/bin"},
            "group": "session:01a1", "owned": true,
            "nested": {"host": "zmx", "group": "shoal", "place": "chat-b559",
                "data": {"socket": "/run/zmx"}, "owned": true, "instance": "16435:1795721037",
                "nested": {"host": "herdr"}},
        }},
        {"origin_host": "rex", "server": "", "origin_place": "place-1", "space": "work",
            "origin": {"host": "rex", "place": "place-1"}},
        {"origin_host": "zmx", "server": "", "origin_place": "place-2", "space": "work",
            "origin": {"host": "zmx", "place": "place-2", "instance": "2:1",
            "nested": {"host": "rex"}}},
        {"origin_host": "tmux", "server": "", "origin_place": "place-3", "space": "work",
            "origin": {"host": "tmux", "place": "place-3",
            "nested": {"host": "tmux"}}},
        {"origin_host": "zellij", "server": "", "origin_place": "place-4", "space": "work",
            "origin": {"host": "zellij", "place": "place-4", "instance": "4:1",
            "nested": {"host": "zellij"}}},
        {"origin_host": "terminal", "server": "", "origin_place": "place-5", "space": "work",
            "origin": {"host": "terminal", "place": "place-5",
            "nested": {"host": "terminal"}}},
        {"origin_host": "herdr", "server": "", "origin_place": "", "space": "work",
            "origin": {"host": "herdr"}},
    ]);
    serde_json::from_value(places).unwrap()
}

#[tokio::test]
async fn a_later_instance_under_a_reused_id_takes_its_record() -> Result<()> {
    let fixture = Arc::new(Fixture::new().await);
    let mut workspaces = Vec::new();
    for name in ["first", "second", "third"] {
        workspaces.push(fixture.workspace(name).await.id);
    }
    let session = |instance: &str| Origin {
        instance: Some(instance.into()),
        ..Origin::created(HostName::Zmx, "shared".into())
    };
    let owner = async || -> Result<Option<SpaceId>> {
        Ok(fixture
            .agents
            .place_owner(&Origin::created(HostName::Zmx, "shared".into()))
            .await?
            .map(|(owner, _)| owner))
    };
    fixture
        .agents
        .record_owned_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspaces[0]),
            session("1:1"),
        )
        .await?;
    // The session ended and another under its name began, before any agent
    // registered in it.
    fixture
        .agents
        .record_owned_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspaces[1]),
            session("2:2"),
        )
        .await?;
    assert_eq!(owner().await?.as_ref(), Some(&workspaces[1]));
    // A late record of the same instance keeps the owner it has.
    fixture
        .agents
        .record_owned_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspaces[2]),
            session("2:2"),
        )
        .await?;
    assert_eq!(owner().await?.as_ref(), Some(&workspaces[1]));
    Ok(())
}

#[tokio::test]
async fn closing_an_earlier_instance_keeps_the_record_that_replaced_it() -> Result<()> {
    let fixture = Arc::new(Fixture::new().await);
    let mut workspaces = Vec::new();
    for name in ["first", "second"] {
        workspaces.push(fixture.workspace(name).await.id);
    }
    let session = |instance: &str| Origin {
        instance: Some(instance.into()),
        ..Origin::created(HostName::Zmx, "shared".into())
    };
    fixture
        .agents
        .record_owned_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspaces[0]),
            session("1:1"),
        )
        .await?;
    // A close read the first record, then a later session's record replaced
    // it before the close forgot what it read.
    let (_, closed) = fixture
        .agents
        .place_owner(&Origin::created(HostName::Zmx, "shared".into()))
        .await?
        .context("the first record")?;
    fixture
        .agents
        .record_owned_place(
            &*fixture.daemon,
            &SpaceSelector::id(&workspaces[1]),
            session("2:2"),
        )
        .await?;
    fixture.agents.forget_owned_place(closed).await?;
    let (owner, kept) = fixture
        .agents
        .place_owner(&Origin::created(HostName::Zmx, "shared".into()))
        .await?
        .context("the later record")?;
    assert_eq!(owner, workspaces[1]);
    assert_eq!(kept.instance.as_deref(), Some("2:2"));
    Ok(())
}

#[tokio::test]
async fn a_place_closes_with_the_workspace_its_record_names() -> Result<()> {
    let fixture = Arc::new(Fixture::new().await);
    let tabbed = fixture.workspace("tabbed").await;
    let other = fixture.workspace("other").await;
    let pane = Origin::created(HostName::Herdr, "w1:p9".into());
    fixture
        .agents
        .record_owned_place(
            &*fixture.daemon,
            &SpaceSelector::id(&tabbed.id),
            pane.clone(),
        )
        .await?;
    assert!(
        fixture
            .agents
            .place_ownership(
                &*fixture.daemon,
                &SpaceSelector::id(&tabbed.id),
                &Origin::created(HostName::Herdr, "w1:p9".into())
            )
            .await?
            == PlaceOwnership::Space
    );
    assert!(
        fixture
            .agents
            .place_ownership(
                &*fixture.daemon,
                &SpaceSelector::id(&other.id),
                &Origin::created(HostName::Herdr, "w1:p9".into())
            )
            .await?
            != PlaceOwnership::Space
    );
    assert!(
        fixture
            .agents
            .place_ownership(
                &*fixture.daemon,
                &SpaceSelector::id(&tabbed.id),
                &Origin::created(HostName::Rex, "w1:p9".into())
            )
            .await?
            != PlaceOwnership::Space
    );
    // A place the daemon does not know is no one's it knows of.
    assert_eq!(
        fixture
            .agents
            .place_ownership(
                &*fixture.daemon,
                &SpaceSelector::id(&tabbed.id),
                &Origin::created(HostName::Herdr, "w1:p8".into())
            )
            .await?,
        PlaceOwnership::Unknown
    );
    // A chat that takes the place over takes it from the workspace.
    let chat = SpaceId::generate();
    fixture
        .agents
        .store
        .write(move |db| record_chat_place(db, &chat, &pane))
        .await?;
    assert_eq!(
        fixture
            .agents
            .place_ownership(
                &*fixture.daemon,
                &SpaceSelector::id(&tabbed.id),
                &Origin::created(HostName::Herdr, "w1:p9".into())
            )
            .await?,
        PlaceOwnership::Elsewhere
    );
    Ok(())
}

#[tokio::test]
async fn a_record_of_a_place_waits_for_its_close() -> Result<()> {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("tabbed").await;
    let pane = Origin::created(HostName::Herdr, "w1:p9".into());
    let closing = fixture.agents.claim_place(&pane).await?;

    let selector = SpaceSelector::id(&workspace.id);
    let recording = (fixture.agents).record_owned_place(&*fixture.daemon, &selector, pane.clone());
    tokio::pin!(recording);
    tokio::select! {
        _ = &mut recording => panic!("recorded a place while its close claimed it"),
        () = guard("a refused claim", fixture.agents.claims.refused.notified()) => {}
    }
    assert!(fixture.agents.place_owner(&pane).await?.is_none());
    closing.release().await?;
    recording.await?;

    let (owner, _) = (fixture.agents.place_owner(&pane).await?).context("the record")?;
    assert_eq!(owner, workspace.id);
    Ok(())
}

#[tokio::test]
async fn a_move_of_the_space_takes_its_agent_away() -> Result<()> {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("moving").await;
    let selector = SpaceSelector::id(&workspace.id);
    let agent_move = async || -> Result<AgentMove> {
        let places = (fixture.agents).space_places(&*fixture.daemon, &selector);
        Ok(places.await?.agent_move)
    };
    assert_eq!(agent_move().await?, AgentMove::None);

    (fixture.recorded.moving.lock().unwrap()).insert(workspace.id.clone());
    assert_eq!(agent_move().await?, AgentMove::Away);
    Ok(())
}
