use super::*;
use crate::{
    GroupSpace,
    managed_rex::{Endpoint, fixture},
    sessions::rex::Shell,
};

fn server(pinned: &fixture::Pinned) -> Result<Server> {
    Server::managed(Endpoint {
        binary: pinned.binary.clone(),
        socket: pinned.endpoint.socket.clone(),
    })
}

fn space<'a>(id: &'a SpaceId, name: &'a str) -> GroupSpace<'a> {
    GroupSpace { id, name }
}

/// A window of `session` running `sleep`, with its block.
async fn window(server: &Server, session: &str, label: &str) -> Result<String> {
    let command = ["/bin/sleep".to_owned(), "60".to_owned()];
    let opened = server
        .open(&Shell {
            session,
            label,
            cwd: Path::new("/"),
            focus: false,
            command: Some(&command),
            beside: None,
        })
        .await?;
    Ok(opened.block)
}

#[tokio::test]
async fn each_space_opens_in_a_session_of_its_own_and_beside_a_block_only_there() -> Result<()> {
    let Some(pinned) = fixture::pinned().await? else {
        return Ok(());
    };
    let (state, server) = (&pinned.state, &server(&pinned)?);
    let (first, second) = (SpaceId::generate(), SpaceId::generate());
    let opens = |near, id, name| {
        opening_place(
            state,
            server,
            Destination {
                near,
                space: space(id, name),
            },
        )
    };

    let group = opens(None, &first, "first").await?;
    let session = group.group.clone().unwrap();
    assert_eq!(opens(None, &first, "renamed").await?, group);
    let other = opens(None, &second, "second").await?;
    assert_ne!(other.group, group.group);
    let listed = fixture::request(&pinned.endpoint, &["ls", "--json"]).await?;
    let listed = String::from_utf8(listed)?;
    assert!(
        listed.contains("\"first\"") && listed.contains("\"second\""),
        "{listed}"
    );

    let inside = Origin {
        place: Some(window(server, &session, "agent").await?),
        group: None,
        ..group.clone()
    };
    assert_eq!(opens(Some(&inside), &first, "first").await?, inside);
    assert_eq!(opens(Some(&inside), &second, "second").await?, other);
    Ok(())
}

#[tokio::test]
async fn removal_moves_the_windows_left_in_a_space_session_to_home() -> Result<()> {
    let Some(pinned) = fixture::pinned().await? else {
        return Ok(());
    };
    let (state, server) = (&pinned.state, &server(&pinned)?);
    let (removed, kept) = (SpaceId::generate(), SpaceId::generate());
    let destination = |id| Destination {
        near: None,
        space: space(id, "work"),
    };
    let session = opening_place(state, server, destination(&removed)).await?;
    let session = session.group.unwrap();
    let other = opening_place(state, server, destination(&kept)).await?;
    let user = window(server, &session, "user").await?;
    let listed = space_sessions(state).await?;
    assert_eq!(listed.len(), 2, "{listed:?}");

    let wrong_owner = Owner::Space(kept.clone());
    close_space_session(state, &session, &wrong_owner).await?;
    assert!(server.window_ids(&session).await?.is_some());

    close_space_session(state, &session, &Owner::Space(removed.clone())).await?;
    assert_eq!(server.window_ids(&session).await?, None);
    let home = Association::home(state).recorded()?.unwrap();
    assert_eq!(server.block(&user).await?.unwrap().session, home);
    let listed = space_sessions(state).await?;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(Some(listed[0].name.clone()), other.group);
    assert_eq!(listed[0].space, kept);

    let ended = other.group.unwrap();
    server.destroy_session(&ended).await?;
    assert_eq!(space_sessions(state).await?.len(), 1);
    close_space_session(state, &ended, &Owner::Space(kept.clone())).await?;
    assert!(space_sessions(state).await?.is_empty());
    assert!(Association::space(state, &kept).recorded()?.is_none());
    Ok(())
}

#[tokio::test]
async fn a_stopped_server_lists_no_sessions_and_keeps_their_associations() -> Result<()> {
    let state = tempfile::tempdir()?;
    let space = SpaceId::generate();
    let association = Association::space(state.path(), &space);
    fs::create_dir_all(association.record.parent().unwrap())?;
    fs::write(&association.record, "session:gone")?;
    assert!(space_sessions(state.path()).await?.is_empty());
    close_space_session(state.path(), "session:gone", &Owner::Space(space)).await?;
    assert_eq!(association.recorded()?.as_deref(), Some("session:gone"));
    Ok(())
}
