//! Whether a firing of a continuing trigger goes to the agent of the space
//! the trigger started for its subject, decided over values.
use std::collections::HashSet;

use shoal_forge_types::items::link::ItemKind;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_protocol::model::Space;
use shoal_protocol::space_state::Presence;

/// What a firing is about: the PR or issue its launch starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    /// What tells one subject from another: a URL's item identity, else
    /// the repository and the number.
    pub key: String,
    /// The item as the launch names it, which the agent reads.
    pub item: String,
}

impl Subject {
    /// The subject of `launch`, none when it starts on no PR or issue.
    pub fn of(launch: &Launch) -> Option<Self> {
        if let Some(StartTarget::Pull(pull)) = &launch.target {
            return Some(Self::url(pull));
        }
        let (kind, choice) = match (&launch.issue, &launch.pr) {
            (Some(issue), _) => (ItemKind::Issue, issue),
            (None, Some(pr)) => (ItemKind::Pr, pr),
            (None, None) => return None,
        };
        Some(match choice.named()? {
            ItemInput::Url(item) => Self::url(item),
            ItemInput::Number(number) => Self {
                key: format!(
                    "{}#{number}",
                    launch.repository.as_deref().unwrap_or_default()
                ),
                item: kind.selector(*number).to_string(),
            },
        })
    }

    fn url(item: &ItemRef) -> Self {
        Self {
            key: item.identity(),
            item: item.to_string(),
        }
    }
}

/// What a firing of a continuing trigger does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Continuation {
    /// The space whose agent takes the firing's task; none to launch as
    /// any firing does.
    pub space: Option<SpaceId>,
    /// The subjects whose spaces ended, each with that space, which the
    /// trigger forgets.
    pub ended: Vec<(String, SpaceId)>,
}

/// What a firing for `subject` does, given the space the trigger last
/// started for each subject, as `started` keeps them by key, and the
/// `live` spaces among them.
pub fn decide(
    subject: &Subject,
    started: &[(String, SpaceId)],
    live: &HashSet<SpaceId>,
) -> Continuation {
    let (kept, ended): (Vec<_>, Vec<_>) =
        (started.iter()).partition(|(_, space)| live.contains(space));
    let space = (kept.into_iter())
        .find(|(key, _)| *key == subject.key)
        .map(|(_, space)| space.clone());
    Continuation {
        space,
        ended: ended.into_iter().cloned().collect(),
    }
}

/// The spaces a firing can continue: those this machine has that are
/// neither done, nor going, nor failed to prepare.
pub fn live(spaces: &[Space]) -> HashSet<SpaceId> {
    (spaces.iter())
        .filter(|space| space.completion.is_none())
        .filter(|space| {
            !matches!(
                space.space_state.presence,
                Presence::Removing | Presence::Failed
            )
        })
        .map(|space| space.id.clone())
        .collect()
}

/// What a continued space's agent receives from a firing of a trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handover {
    /// A review request of what the firing's launch, a start of a new
    /// reviewer, names; its task, where it has one, follows as a message.
    Review {
        message: Option<String>,
    },
    Message(String),
}

/// What the agent of the space continued for `subject` receives from the
/// trigger `name`'s firing of `launch`.
pub fn handover(name: &str, subject: &Subject, launch: &Launch) -> Handover {
    let message = message(name, subject, &launch.task);
    match launch.starts_reviewer() {
        true => Handover::Review {
            message: (!launch.task.is_empty()).then_some(message),
        },
        false => Handover::Message(message),
    }
}

/// The message a continued space's agent receives from the trigger `name`
/// for `subject`: the firing's task, else a note that the trigger fired.
fn message(name: &str, subject: &Subject, task: &[String]) -> String {
    let fired = format!("Trigger {name} fired again for {}.", subject.item);
    match task.is_empty() {
        true => fired,
        false => format!("{fired}\n\n{}", task.join(" ")),
    }
}

#[cfg(test)]
mod tests;
