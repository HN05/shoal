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
/// Shoal stopped the agent wakes it. A session that ends as its agent moves
/// to a new place, as a conversion moves it, gives way to the agent's next.
/// Returns whether the session still runs once this terminal left it.
pub async fn here(
    caller: Caller<'_>,
    target: Target,
    session: Option<String>,
    attaching: &impl Attaching,
) -> Result<bool> {
    let paths = caller.paths;
    report_attach(paths, &target).await?;
    let steps = sessions::Steps {
        paths,
        env: caller.env,
        attaching,
    };
    if target.shows_conversation(paths, session.as_deref()).await? {
        steps.show_conversation(&target).await?;
        return Ok(true);
    }
    let sessions = target.sessions(paths).await?;
    let (mut target, mut session) = steps.awake_session(target, session, sessions).await?;
    loop {
        let number = Selector::from(target.number()).to_string();
        if crate::terminal::attach(&number, &session, caller.env).await? {
            return Ok(true);
        }
        match steps.moved_session(target).await? {
            Some(moved) => (target, session) = moved,
            None => return Ok(false),
        }
    }
}

/// Tell the daemon of the attach: attaching is the user's interaction with
/// the space's agent.
async fn report_attach(paths: &CommandPaths, target: &Target) -> Result<()> {
    crate::client::agents::report_attach(paths, SpaceSelector::id(target.id())).await
}
