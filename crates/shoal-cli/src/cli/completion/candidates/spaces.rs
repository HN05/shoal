//! Spaces as completion offers them: live ones judged by the typed
//! command's request, resumable ones and removed ones.
use shoal_protocol::reach::Question;
use shoal_selectors::Selector;
use std::collections::HashMap;

use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::{decorate::Target, typed::Typed};
use crate::{
    cli::ui,
    client::connection::CommandPaths,
    model::{Space, Workspace},
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::model::Offer;
use shoal_protocol::space_names::SpaceName;

impl Typed {
    /// This machine's workspaces, and for `Target::Spaces` its chats too,
    /// as the typed command's request judges them.
    pub(super) async fn live_spaces(
        &self,
        paths: &CommandPaths,
        workspaces: &[Workspace],
        target: Target,
    ) -> Result<Vec<CompletionCandidate>> {
        let offers = self.offers(paths).await;
        let mut candidates: Vec<_> = (workspaces.iter())
            .filter_map(|w| {
                let candidate = space_candidate(w.number, &w.name);
                offered(candidate, w.name.to_string(), offers.get(&w.id))
            })
            .collect();
        if target == Target::Spaces {
            candidates.extend(chat_candidates(paths, &offers).await?);
        }
        Ok(candidates)
    }

    /// The daemon's verdicts on this machine's spaces for the typed command's
    /// request. None, which offers every space, without a request or while the
    /// daemon cannot say.
    async fn offers(&self, paths: &CommandPaths) -> HashMap<SpaceId, Offer> {
        let Some(acting) = &self.acting else {
            return HashMap::new();
        };
        let judged = crate::client::spaces::judged_here(paths, acting.operation()).await;
        let judged = judged.unwrap_or_default().into_iter();
        judged.map(|judged| (judged.space, judged.offer)).collect()
    }
}

/// `workspaces`, each described by what resuming it would bring back, and
/// the stopped chats.
pub(super) async fn resumable(
    paths: &CommandPaths,
    workspaces: Vec<Workspace>,
) -> Result<Vec<CompletionCandidate>> {
    let summaries = ui::saved_summaries(paths).await;
    let mut candidates: Vec<_> = workspaces
        .into_iter()
        .map(|w| {
            let status = ui::saved_status(summaries.get(&w.id))
                .map_or_else(|| ui::NOTHING_TO_RESUME.into(), |(text, _)| text);
            let help = format!("{}: {status}", w.name);
            space_candidate(w.number, &w.name).help(Some(help.into()))
        })
        .collect();
    candidates.extend(stopped_chat_candidates(
        crate::client::spaces::list(paths, Question::Control)
            .await?
            .into_chats(),
    ));
    Ok(candidates)
}

/// The removed spaces, by their IDs, since they have no number.
pub(super) async fn removed(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let removed = crate::client::removal::removed(paths).await?;
    Ok((removed.into_iter())
        .map(|space| {
            let help = format!("{} (removed)", space.name);
            CompletionCandidate::new(space.space_id.to_string()).help(Some(help.into()))
        })
        .collect())
}

/// A space as completion offers it: its number, which selects it, with
/// its name, which does not, as its description.
fn space_candidate(number: SpaceNumber, name: &SpaceName) -> CompletionCandidate {
    CompletionCandidate::new(Selector::from(number).to_string()).help(Some(name.to_string().into()))
}

fn chat_candidate(chat: &Space, kind: &str) -> CompletionCandidate {
    let help = format!("{} ({kind})", chat.name);
    CompletionCandidate::new(Selector::from(chat.number).to_string()).help(Some(help.into()))
}

/// `candidate` as `offer` shows it: described by why the command refuses
/// it, or left out where it lacks what the command acts on.
pub(in crate::cli::completion) fn offered(
    candidate: CompletionCandidate,
    name: String,
    offer: Option<&Offer>,
) -> Option<CompletionCandidate> {
    match offer {
        None | Some(Offer::Accepted) => Some(candidate),
        Some(Offer::Refused { reason }) => {
            Some(candidate.help(Some(format!("{name}: {reason}").into())))
        }
        Some(Offer::Lacking) => None,
    }
}

async fn chat_candidates(
    paths: &CommandPaths,
    offers: &HashMap<SpaceId, Offer>,
) -> Result<Vec<CompletionCandidate>> {
    let chats = crate::client::spaces::list(paths, Question::Control)
        .await?
        .into_chats();
    Ok((chats.iter())
        .filter_map(|chat| {
            let kind = match chat.space_state.live() {
                false => STOPPED_CHAT,
                true => "chat",
            };
            let label = format!("{} ({kind})", chat.name);
            offered(chat_candidate(chat, kind), label, offers.get(&chat.id))
        })
        .collect())
}

pub(in crate::cli::completion) fn stopped_chat_candidates(
    chats: Vec<Space>,
) -> Vec<CompletionCandidate> {
    chats
        .iter()
        .filter(|chat| !chat.space_state.live())
        .map(|chat| chat_candidate(chat, STOPPED_CHAT))
        .collect()
}

pub(in crate::cli::completion) const STOPPED_CHAT: &str = "stopped chat";
