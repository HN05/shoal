//! `shoal attach`'s steps, which a local attach and the worker for a user on
//! another machine both take. The caller passes in what it does its own way
//! through [`Attaching`].
mod conversation;
mod elsewhere;
mod restores;
mod sessions;
mod starts;
mod target;

use anyhow::Result;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_selectors::Selector;

use crate::{
    caller::Caller, client::connection::CommandPaths, model::QueueEntry, terminal::Session,
};

pub use conversation::Shown;
pub use elsewhere::for_viewer;
use restores::{POLL, WAIT};
use sessions::Moved;
pub use starts::entry_session;
pub use target::Target;

/// What a caller of attach does its own way: picking a session and telling
/// the user what starts and what no agent receives.
pub trait Attaching: Sync {
    /// The one of `sessions`, several an attach that named none offers,
    /// that the user picks.
    fn pick_session<'a>(&self, sessions: &[&'a Session]) -> Result<&'a Session>;

    /// Tell the user of the stopped `commands`, each as its arguments, of
    /// the space numbered and named `space`, which no agent receives.
    fn stopped_commands(&self, space: (SpaceNumber, &SpaceName), commands: &[Vec<String>]);

    /// Tell the user that the queued restore or launch `entry` starts.
    fn resuming(&self, entry: &QueueEntry) -> Result<()>;

    /// Show what the conversation of an agent served over ACP brings.
    fn show_conversation(&self, shown: Shown<'_>);

    /// The lines the user types to the agent, each a message, until the
    /// input ends.
    fn typed_messages(&self) -> tokio::sync::mpsc::UnboundedReceiver<String>;
}

/// Attach this terminal to a session of `target`: the one `session` names,
/// else its only one or one `attaching` picks, once the agent there runs.
/// An agent served over ACP shows its conversation instead, which takes
/// the user's messages.
/// With no session named and none showing an agent, an agent that sleeps
/// wakes first, and a stopped one when no session is left; a session where
/// Shoal stopped the agent wakes it. While a move takes the space, the
/// attach waits for the move to end. A session that ends as its agent moves
/// to a new place, as a conversion moves it, gives way to the agent's next.
/// One that ends as a move takes the space to another joined machine ends
/// the attach with that machine, which the caller follows the space to.
pub async fn here(
    caller: Caller<'_>,
    target: Target,
    session: Option<String>,
    attaching: &impl Attaching,
) -> Result<Detached> {
    let paths = caller.paths;
    report_attach(paths, &target).await?;
    let steps = sessions::Steps {
        paths,
        env: caller.env,
        attaching,
    };
    if target.shows_conversation(paths, session.as_deref()).await? {
        steps.show_conversation(&target).await?;
        return Ok(Detached::Left { open: true });
    }
    let sessions = target.sessions(paths).await?;
    let (mut target, mut session) = match steps.first_session(target, session, sessions).await? {
        Moved::Here(target, session) => (target, *session),
        Moved::Elsewhere { machine } => return Ok(Detached::Moved { machine }),
    };
    loop {
        let number = Selector::from(target.number()).to_string();
        if crate::terminal::attach(&number, &session, caller.env).await? {
            return Ok(Detached::Left { open: true });
        }
        match steps.moved_session(target).await? {
            Some(Moved::Here(moved, next)) => (target, session) = (moved, *next),
            Some(Moved::Elsewhere { machine }) => return Ok(Detached::Moved { machine }),
            None => return Ok(Detached::Left { open: false }),
        }
    }
}

/// How an attach on this terminal ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Detached {
    /// The terminal left the session, which still runs when `open`.
    Left { open: bool },
    /// A move took the space to the joined machine `machine`.
    Moved { machine: String },
}

/// Tell the daemon of the attach: attaching is the user's interaction with
/// the space's agent.
async fn report_attach(paths: &CommandPaths, target: &Target) -> Result<()> {
    crate::client::agents::report_attach(paths, SpaceSelector::id(target.id())).await
}
