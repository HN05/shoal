use anyhow::Result;
use clap_complete::engine::CompletionCandidate;
use shoal_protocol::entities::Candidate;
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Accepts, Kind, Names, Section, Selector, Typing, Word};

use super::super::typed::Typed;
use crate::client::connection::CommandPaths;
use crate::model::Spaces;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::repository::Selector as RepositorySelector;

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

/// What a blocker argument takes, as its parser reads it.
const BLOCKERS: Accepts = Accepts {
    kinds: shoal_protocol::progress::NamedBlocker::POSITION.kinds(),
    sets: false,
    members: false,
    owned: true,
};

impl Typed {
    /// What completes `current` as a new blocker of the space the command
    /// acts on: the entities a blocker takes, but that space.
    pub(super) async fn new_blockers(
        &self,
        paths: &CommandPaths,
        current: &str,
    ) -> Result<Vec<CompletionCandidate>> {
        let found = self.selector_entities(paths, BLOCKERS, current).await?;
        let spaces = crate::client::spaces::list(paths, Question::Read).await?;
        let blocked = self.acting_space(self.workspace.as_ref(), &spaces);
        Ok(without_space(found, blocked.map(|space| space.number)))
    }

    /// The entities the daemon names that complete `current` at a position
    /// that `accepts`, with the machines of the hub where it takes them.
    pub(super) async fn selector_entities(
        &self,
        paths: &CommandPaths,
        accepts: Accepts,
        current: &str,
    ) -> Result<Vec<CompletionCandidate>> {
        let typing = Typing::of(current);
        if let Typing::Entry { owner, section } = typing {
            return match accepts.members {
                true => section_entries(paths, owner, section).await,
                false => Ok(Vec::new()),
            };
        }
        let kinds = accepts.numbered(&typing);
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let owner = match typing {
            Typing::After(owner) => Some(owner),
            _ => None,
        };
        let machines = owner.is_none() && kinds.contains(&Kind::Machine);
        let (mut candidates, named) = tokio::join!(
            self.machines(paths, machines),
            self.named_entities(paths, kinds, owner)
        );
        candidates.extend(named?);
        Ok(candidates)
    }

    /// The hub's machines when `wanted`. Asking the hub may take long, and
    /// a machine in no hub has none to list, so a lookup that fails or
    /// outlasts its part of the limit leaves the other kinds to complete.
    async fn machines(&self, paths: &CommandPaths, wanted: bool) -> Vec<CompletionCandidate> {
        if !wanted {
            return Vec::new();
        }
        let members = tokio::time::timeout(self.limit.remote(), super::machines::members(paths));
        members.await.ok().and_then(Result::ok).unwrap_or_default()
    }

    /// The entities of `kinds` this machine's daemon names after `owner`,
    /// or without one in the space and repository the command acts in.
    async fn named_entities(
        &self,
        paths: &CommandPaths,
        kinds: Vec<Kind>,
        owner: Option<Selector>,
    ) -> Result<Vec<CompletionCandidate>> {
        let alone = owner.is_none();
        let named_repository = self.repository.is_some();
        let kinds = match alone && self.daemon_resolves_target {
            true => known_without_context(kinds, named_repository),
            false => kinds,
        };
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let spaces = match alone && kinds.iter().any(|kind| IN_CONTEXT.contains(kind)) {
            true => Some(crate::client::spaces::list(paths, Question::Read).await?),
            false => None,
        };
        let (context, repository) = match &spaces {
            Some(spaces) => {
                let acting = self.acting_space(self.workspace.as_ref(), spaces);
                let context = acting.map(|space| SpaceSelector::id(&space.id));
                (context, self.items_repository(spaces)?)
            }
            None => (None, None),
        };
        let named =
            crate::client::spaces::selector_candidates(paths, kinds, owner, context, repository);
        Ok(named.await?.iter().map(entity_candidate).collect())
    }

    /// The repository whose issues, PRs and CI runs complete without an
    /// owner where the line decides it, among the `spaces` listed: the one
    /// `--repo` names, else that of the space a launch goes in, such as
    /// `--parent`'s; none leaves it to the space the command acts in.
    pub(in crate::cli::completion) fn items_repository(
        &self,
        spaces: &Spaces,
    ) -> Result<Option<RepositorySelector>> {
        if let Some(name) = self.repository.clone() {
            let named = crate::repository::named_in(name, self.directory.as_deref())?;
            return Ok(Some(named));
        }
        let launch = [&self.in_workspace, &self.parent, &self.copy].map(Option::as_ref);
        let launched = super::launch_repository(None, launch, spaces)?;
        Ok(launched.map(RepositorySelector::from))
    }
}

/// The entries of `section` of `owner` that the caller reads. A section
/// the forge or Git lists completes none, since completion asks neither.
async fn section_entries(
    paths: &CommandPaths,
    owner: Selector,
    section: Section,
) -> Result<Vec<CompletionCandidate>> {
    if !section.entries_recorded() {
        return Ok(Vec::new());
    }
    let part = crate::client::overviews::SectionPart::default();
    let content = crate::client::overviews::section(paths, owner, section, None, None, part);
    let entry = |name: &String| CompletionCandidate::new(format!("{owner}/{section}/{name}"));
    Ok(content.await?.entry_names().iter().map(entry).collect())
}

/// `candidates` without the space `blocked`, which cannot block itself.
pub(in crate::cli::completion) fn without_space(
    candidates: Vec<CompletionCandidate>,
    blocked: Option<SpaceNumber>,
) -> Vec<CompletionCandidate> {
    let Some(blocked) = blocked else {
        return candidates;
    };
    let blocked = Selector::Space(blocked).to_string();
    let other = |candidate: &CompletionCandidate| candidate.get_value() != blocked.as_str();
    candidates.into_iter().filter(other).collect()
}

/// The `kinds` that complete while an issue, PR or set names the space the
/// command acts in, which only the daemon resolves: those
/// that need no space, and items of a repository the command names.
pub(in crate::cli::completion) fn known_without_context(
    kinds: Vec<Kind>,
    named_repository: bool,
) -> Vec<Kind> {
    let known = |kind: &Kind| match kind {
        Kind::Issue | Kind::Pr | Kind::Ci => named_repository,
        kind => !IN_CONTEXT.contains(kind),
    };
    kinds.into_iter().filter(known).collect()
}

pub(in crate::cli::completion) fn word_candidate(word: &Word) -> CompletionCandidate {
    let help = match word.names {
        Names::Set(kind) => Some(plural(kind)),
        Names::Property(property) => Some(property.value_type().noun().to_owned()),
        Names::Group => Some("properties".to_owned()),
        Names::Section(_) | Names::Filter(_) | Names::Literal => None,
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
