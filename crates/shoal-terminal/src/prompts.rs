use std::borrow::Cow;

use anyhow::{Context as _, Result};

use super::{
    here::{current_origin, with_instance},
    hosts::keeps_agents_in_sessions,
    named,
};
use crate::{agents::TypedPrompts, config::Effective, env::Environment, sessions::Origin};

/// The line that opens each prompt with which Shoal starts an agent's turn
/// to deliver its updates.
pub const WAKE_HEADING: &str = "Shoal started this turn with these updates:";

/// Whether Shoal, rather than the user, submitted `prompt`: a wake prompt,
/// which a draft the user left in the input precedes when Shoal types it
/// there.
pub fn submitted_by_shoal(prompt: &str) -> bool {
    prompt.contains(WAKE_HEADING)
}

/// `text` without the control characters, other than newlines and tabs, that
/// a terminal takes as keys rather than text, such as the escape sequence
/// that ends a bracketed paste.
pub fn typable(text: &str) -> Cow<'_, str> {
    let typed_as_text = |c: char| !c.is_control() || matches!(c, '\n' | '\t');
    match text.chars().all(typed_as_text) {
        true => Cow::Borrowed(text),
        false => Cow::Owned(text.chars().filter(|&c| typed_as_text(c)).collect()),
    }
}

/// Submit `text` as a prompt in `place`, as if pasted and sent: bracketed
/// paste keeps it one prompt, and Enter in the same write submits it rather
/// than ending the paste.
pub(crate) async fn submit_prompt(place: &Origin, text: &str) -> Result<()> {
    send_keys(place, &format!("\x1b[200~{text}\x1b[201~\r")).await
}

pub async fn send_keys(place: &Origin, keys: &str) -> Result<()> {
    let host = named(place.host);
    let types = host
        .types()
        .with_context(|| format!("Shoal cannot type into places of {}", host.name()))?;
    types.send_keys(place, keys).await
}

/// Whether Shoal can type a prompt to an agent that the process that
/// inherited `env` starts under `settings`.
pub fn typed_prompts(settings: &Effective, env: &Environment) -> TypedPrompts {
    match keeps_agents_in_sessions(settings, env) || PromptSession::current(env).is_some() {
        true => TypedPrompts::Available,
        false => TypedPrompts::Unavailable,
    }
}

/// The session this process runs in, where an agent's wrapper can type a
/// prompt for it: the place the daemon records for its execution, or the
/// session nested in it, which takes prompts whether or not the place still
/// shows it, in a host that types into its places.
#[derive(Clone)]
pub struct PromptSession {
    place: Origin,
}

impl PromptSession {
    pub fn current(env: &Environment) -> Option<Self> {
        let place = current_origin(env).filter(|place| place.place.is_some())?;
        let place = place.into_typed();
        named(place.host).types()?;
        Some(Self { place })
    }

    /// The session with what tells its place apart from a later place under
    /// its ID, read while this process, which inherited `env`, still runs in
    /// it, so its prompts never reach a place a restarted host gave the ID.
    pub async fn pinned(mut self, env: &Environment) -> Result<Self> {
        self.place = with_instance(named(self.place.host), self.place, env).await?;
        Ok(self)
    }

    pub async fn submit(&self, text: &str) -> Result<()> {
        submit_prompt(&self.place, text).await
    }
}

#[cfg(test)]
mod tests;
