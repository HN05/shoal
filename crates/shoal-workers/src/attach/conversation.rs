//! `shoal attach` on an agent served over ACP, which has no terminal of its
//! own: the caller shows the session's events as they arrive, and each line
//! the user types goes to the agent as the user's message.
use anyhow::{Result, bail};
use shoal_protocol::{protocol::AlertTarget, space_names::SpaceSelector};
use shoal_selectors::Selector;

use super::{Attaching, Target};
use crate::client::{
    connection::{self, CommandPaths},
    transcripts::events::{EventFollow, FollowedEvents, follow_session_events},
};
use shoal_protocol::references::WrittenIn;

/// What the conversation view shows.
pub enum Shown<'a> {
    /// What comes of the session's files.
    Followed(&'a FollowedEvents),
    /// A message the user typed, which went to the agent.
    Sent,
}

/// Show the conversation of `target`'s agent, once the agent reported its
/// session, until the user's input ends. The agent goes on.
pub(super) async fn show(
    paths: &CommandPaths,
    target: &Target,
    attaching: &impl Attaching,
) -> Result<()> {
    let space = SpaceSelector::id(target.id());
    let mut follow = followed(paths, target).await?;
    let mut typed = attaching.typed_messages();
    loop {
        tokio::select! {
            followed = follow.next() => attaching.show_conversation(Shown::Followed(&followed?)),
            message = typed.recv() => match message {
                Some(message) if message.trim().is_empty() => {}
                Some(message) => {
                    send(paths, &space, message).await?;
                    attaching.show_conversation(Shown::Sent);
                }
                None => return Ok(()),
            },
        }
    }
}

/// The follow of `target`'s agent's session, once the agent reports one, as
/// its wrapper does once the agent starts it.
async fn followed(paths: &CommandPaths, target: &Target) -> Result<EventFollow<CommandPaths>> {
    let deadline = tokio::time::Instant::now() + super::WAIT;
    let space = SpaceSelector::id(target.id());
    loop {
        let follow =
            follow_session_events(paths.clone(), space.clone(), None, Default::default()).await;
        match follow {
            Err(error) if connection::not_found(&error) => {
                if tokio::time::Instant::now() >= deadline {
                    bail!(
                        "{} has no agent session after {} seconds; shoal attach {} attaches once it has one",
                        target.name(),
                        super::WAIT.as_secs(),
                        Selector::from(target.number())
                    );
                }
                tokio::time::sleep(super::POLL).await;
            }
            follow => return follow,
        }
    }
}

/// Send `message` to the agent of `space`, as the user's message.
async fn send(paths: &CommandPaths, space: &SpaceSelector, message: String) -> Result<()> {
    let to = AlertTarget::Space {
        space: space.clone(),
    };
    crate::client::alerts::send(to, None, WrittenIn::HERE, message, Vec::new())
        .send(paths)
        .await?;
    Ok(())
}
