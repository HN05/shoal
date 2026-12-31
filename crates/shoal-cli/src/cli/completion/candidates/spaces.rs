use shoal_protocol::reach::Question;
use shoal_selectors::Selector;
use std::collections::HashMap;

use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::{decorate::Target, typed::Typed};
use crate::{
    cli::ui,
    client::connection::CommandPaths,
    model::{Space, Spaces, Workspace},
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::model::Offer;

impl Typed {
    pub(super) async fn live_spaces(
        &self,
        paths: &CommandPaths,
        workspaces: &[Workspace],
        target: Target,
    ) -> Result<Vec<CompletionCandidate>> {
        let offers = self.offers(paths).await;
        let mut candidates: Vec<_> = (workspaces.iter())
            .filter_map(|w| {
                let candidate = space_candidate(w.number, w.name.to_string());
                offered(candidate, w.name.to_string(), offers.get(&w.id))
            })
            .collect();
        if target == Target::Spaces {
            let listed = crate::client::spaces::list(paths, Question::Read).await?;
            let without = without_worktree(listed);
            candidates.extend(without.iter().filter_map(|space| {
                let help = described(space);
                let candidate = space_candidate(space.number, help.clone());
                offered(candidate, help, offers.get(&space.id))
            }));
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
            space_candidate(w.number, help)
        })
        .collect();
    let listed = crate::client::spaces::list(paths, Question::Control).await?;
    candidates.extend(stopped_candidates(without_worktree(listed)));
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
/// `help`, such as its name, which does not, as its description.
fn space_candidate(number: SpaceNumber, help: String) -> CompletionCandidate {
    CompletionCandidate::new(Selector::from(number).to_string()).help(Some(help.into()))
}

fn without_worktree(listed: Spaces) -> Vec<Space> {
    let mut spaces = listed.into_parties();
    spaces.retain(|space| space.worktree().is_none());
    spaces
}

/// The name of a space, marked when its agent stopped.
fn described(space: &Space) -> String {
    match space.space_state.live() {
        true => space.name.to_string(),
        false => format!("{} ({STOPPED})", space.name),
    }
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

pub(in crate::cli::completion) fn stopped_candidates(
    spaces: Vec<Space>,
) -> Vec<CompletionCandidate> {
    (spaces.iter())
        .filter(|space| !space.space_state.live())
        .map(|space| space_candidate(space.number, described(space)))
        .collect()
}

pub(in crate::cli::completion) const STOPPED: &str = "stopped";
