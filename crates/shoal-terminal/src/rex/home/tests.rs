use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::{
    GroupSpace,
    managed_rex::{Endpoint, fixture},
};

fn server(pinned: &fixture::Pinned) -> Result<Server> {
    Server::managed(Endpoint {
        binary: pinned.binary.clone(),
        socket: pinned.endpoint.socket.clone(),
    })
}

fn shell<'a>(
    space: &'a SpaceId,
    opening: HomeOpening<'a>,
    recorded: &'a [Origin],
) -> HomeShell<'a> {
    HomeShell {
        space: GroupSpace {
            id: space,
            name: "work",
        },
        cwd: Path::new("/"),
        opening,
        recorded,
    }
}

#[tokio::test]
async fn an_open_reuses_the_spaces_running_home_shell_unless_asked_for_another() -> Result<()> {
    let Some(pinned) = fixture::pinned().await? else {
        return Ok(());
    };
    let (state, server) = (&pinned.state, &server(&pinned)?);
    let space = SpaceId::generate();

    let first = open_shell(state, server, shell(&space, HomeOpening::Reuse, &[])).await?;
    assert!(first.created);
    let home = home_session(state, server).await?;
    let block = server.block(first.place.id()).await?.unwrap();
    assert_eq!(block.session, home);

    let recorded = [first.place.clone()];
    let again = open_shell(state, server, shell(&space, HomeOpening::Reuse, &recorded)).await?;
    assert!(!again.created);
    assert_eq!(again.place.id(), first.place.id());
    let another = open_shell(state, server, shell(&space, HomeOpening::Window, &recorded)).await?;
    assert!(another.created);
    assert_ne!(another.place.id(), first.place.id());

    server.close(first.place.id()).await?;
    let reopened = open_shell(state, server, shell(&space, HomeOpening::Reuse, &recorded)).await?;
    assert!(reopened.created);
    Ok(())
}

#[tokio::test]
async fn a_split_opens_beside_a_block_of_the_server_only() -> Result<()> {
    let Some(pinned) = fixture::pinned().await? else {
        return Ok(());
    };
    let (state, server) = (&pinned.state, &server(&pinned)?);
    let space = SpaceId::generate();
    let caller = fixture::new_block(&pinned.endpoint, "elsewhere", &["/bin/sleep", "60"]).await?;
    let mut beside = shell_place(server, caller.block.as_str().to_owned());
    beside.owned = false;

    let split = open_shell(
        state,
        server,
        shell(&space, HomeOpening::Split(&beside), &[]),
    )
    .await?;
    let block = server.block(split.place.id()).await?.unwrap();
    assert_eq!(block.session, caller.session.as_str());

    beside.data.insert("server".into(), "/personal".into());
    let refused = open_shell(
        state,
        server,
        shell(&space, HomeOpening::Split(&beside), &[]),
    )
    .await;
    let error = format!("{:#}", refused.err().unwrap());
    assert!(error.contains("--split"), "{error}");
    Ok(())
}
