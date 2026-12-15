use super::{Demo, Environment, HostName, Origin, Path, Server, Start, Typed};
use crate::{sessions::rex::Shell, typed};
use anyhow::{Context as _, Result};

#[derive(Debug)]
pub(super) struct MissingBlock;

impl std::fmt::Display for MissingBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the Rex block is gone")
    }
}

async fn session_of(server: &Server, origin: &Origin) -> Result<String> {
    match &origin.place {
        Some(block) => Ok(server.block(block).await?.context(MissingBlock)?.session),
        None => origin
            .group
            .clone()
            .context("the Rex origin names no session"),
    }
}

/// The origin of `block`, which Shoal opened beside `origin`, named as a
/// process in it names its own.
fn opened(origin: &Origin, block: String) -> Origin {
    Origin {
        group: None,
        place: Some(block),
        owned: true,
        ..origin.clone()
    }
}

impl crate::Dedicated for super::Rex {
    fn state<'a>(&self, origin: &'a Origin) -> Option<&'a Path> {
        Server::managed_state(&origin.data)
    }

    fn connect<'a>(
        &'a self,
        state: &'a Path,
        destination: crate::Destination<'a>,
        env: &'a Environment,
        http: &'a shoal_http::LazyClient,
    ) -> futures_util::future::BoxFuture<'a, Result<Origin>> {
        Box::pin(async move {
            let endpoint = crate::managed_rex::connect(state, http.get()?, env).await?;
            let server = Server::managed(endpoint)?;
            match destination {
                crate::Destination::Origin(origin) => Ok(Origin {
                    data: server.data(),
                    ..origin.clone()
                }),
                crate::Destination::Configured { label, association } => {
                    let session = server.managed_session(label, association).await?;
                    Ok(group(&server, session))
                }
            }
        })
    }
}

fn server_of(origin: Option<&Origin>, env: &Environment) -> Result<Server> {
    match origin {
        Some(origin) => Server::recorded(&origin.data),
        None => Server::here(env),
    }
}

pub(super) async fn session(
    near: Option<&Origin>,
    label: &str,
    cwd: &Path,
    env: &Environment,
) -> Result<Origin> {
    let server = server_of(near, env)?;
    server.ensure_supported().await?;
    let session = server.session(label, cwd).await?;
    Ok(group(&server, session))
}

fn group(server: &Server, session: String) -> Origin {
    Origin {
        host: HostName::Rex,
        group: Some(session),
        place: None,
        data: server.data(),
        owned: false,
        instance: None,
        nested: None,
    }
}

/// Open a block for `start` in its origin's session, in a window of its own
/// or splitting the caller's block, running its command and then a shell,
/// which follows the shell directive once at its prompt.
pub(super) async fn open_block(start: &Start<'_>) -> Result<Origin> {
    let origin = start
        .origin
        .context("Shoal has no Rex session to open a window in")?;
    let server = Server::recorded(&origin.data)?;
    server.ensure_supported().await?;
    let session = session_of(&server, origin).await?;
    let typed = Typed::new(start.state, start.argv, start.env)?;
    let block = server
        .open(&Shell {
            session: &session,
            label: start.label,
            cwd: start.cwd,
            focus: start.focus,
            command: Some(typed.command()),
            beside: start.split,
        })
        .await?;
    let place = opened(origin, block.block);
    finish(&server, place, typed.hand_over()).await
}

/// Open a background window for the demo and type its worker there, which
/// needs the block it runs in, once the shell is at its prompt.
pub(super) async fn start_demo(demo: &Demo<'_>) -> Result<Origin> {
    let origin = demo
        .origin
        .context("Shoal has no Rex session to open a window in")?;
    let server = Server::recorded(&origin.data)?;
    server.ensure_supported().await?;
    let session = session_of(&server, origin).await?;
    let block = server
        .open(&Shell {
            session: &session,
            label: demo.label,
            cwd: demo.cwd,
            focus: false,
            command: None,
            beside: None,
        })
        .await?;
    let place = opened(origin, block.block);
    let result = hand_over_demo(demo, &server, &place).await;
    finish(&server, place, result).await
}

async fn hand_over_demo(demo: &Demo<'_>, server: &Server, place: &Origin) -> Result<()> {
    let typed = Typed::ending_shell(demo.state, &(demo.worker)(place)?, demo.env)?;
    typed::await_prompt(|| server.canonical(place.id())).await;
    server.send(place.id(), typed.text()).await?;
    typed.hand_over()
}

async fn finish(server: &Server, place: Origin, result: Result<()>) -> Result<Origin> {
    if let Err(error) = result {
        if let Err(close) = server.close(place.id()).await {
            return Err(error.context(format!(
                "could not close Rex block {} after the launch failed: {close:#}",
                place.id()
            )));
        }
        return Err(error);
    }
    Ok(place)
}
