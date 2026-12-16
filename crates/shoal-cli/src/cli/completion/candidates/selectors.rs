use anyhow::Result;
use clap_complete::engine::CompletionCandidate;
use shoal_protocol::entities::Candidate;
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Accepts, Kind, Names, Typing, Word};

use super::super::typed::Typed;
use crate::client::connection::CommandPaths;

/// The kinds whose items, typed without their owner, take it from the
/// space the command acts in: its repository or the space itself.
const IN_CONTEXT: [Kind; 5] = [
    Kind::Issue,
    Kind::Pr,
    Kind::Ci,
    Kind::Thread,
    Kind::Approval,
];

/// The words of the selector grammar that complete `current` at a
/// position that `accepts`, which need no lookup.
pub(in crate::cli::completion) fn words(
    accepts: Accepts,
    current: &str,
) -> Vec<CompletionCandidate> {
    let words = accepts.words(&Typing::of(current));
    words.iter().map(word_candidate).collect()
}

impl Typed {
    /// The entities the daemon names that complete `current` at a position
    /// that `accepts`.
    pub(super) async fn selector_entities(
        &self,
        paths: &CommandPaths,
        accepts: Accepts,
        current: &str,
    ) -> Result<Vec<CompletionCandidate>> {
        let typing = Typing::of(current);
        let kinds = accepts.numbered(&typing);
        let mut candidates = Vec::new();
        if kinds.is_empty() {
            return Ok(candidates);
        }
        let owner = match typing {
            Typing::After(owner) => Some(owner),
            _ => None,
        };
        // A machine in no hub has no members to list, which leaves the
        // other kinds to complete.
        if owner.is_none() && kinds.contains(&Kind::Machine) {
            candidates.extend(super::machines::members(paths).await.unwrap_or_default());
        }
        let context = match owner.is_none() && kinds.iter().any(|kind| IN_CONTEXT.contains(kind)) {
            true => self.context_space(paths).await?,
            false => None,
        };
        let named = crate::client::spaces::selector_candidates(paths, kinds, owner, context);
        candidates.extend(named.await?.iter().map(entity_candidate));
        Ok(candidates)
    }

    /// The space a selector without its owner takes its owner from: the
    /// one the command acts in.
    async fn context_space(&self, paths: &CommandPaths) -> Result<Option<SpaceSelector>> {
        let spaces = crate::client::spaces::list(paths, Question::Read).await?;
        let acting = self.acting_space(self.workspace.as_ref(), &spaces);
        Ok(acting.map(|space| SpaceSelector::id(&space.id)))
    }
}

pub(in crate::cli::completion) fn word_candidate(word: &Word) -> CompletionCandidate {
    let help = match word.names {
        Names::Set(kind) => Some(plural(kind)),
        Names::Section(_) | Names::Filter(_) => None,
    };
    CompletionCandidate::new(word.text.clone()).help(help.map(Into::into))
}

pub(in crate::cli::completion) fn entity_candidate(candidate: &Candidate) -> CompletionCandidate {
    let value = candidate.selector.to_string();
    CompletionCandidate::new(value).help(Some(candidate.name.clone().into()))
}

fn plural(kind: Kind) -> String {
    match kind {
        Kind::Repository => "repositories".to_owned(),
        kind => format!("{}s", kind.noun()),
    }
}
