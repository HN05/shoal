use std::collections::HashSet;

use shoal_forge_types::items::link::ItemKind;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_protocol::model::Space;
use shoal_protocol::space_state::Presence;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    /// A URL's item identity, else the repository and the number.
    pub key: String,
    pub item: String,
}

impl Subject {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Continuation {
    /// None to launch as any firing does.
    pub space: Option<SpaceId>,
    pub ended: Vec<(String, SpaceId)>,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handover {
    /// The launch's task, where it has one, follows as a message.
    Review {
        message: Option<String>,
    },
    Message(String),
}

pub fn handover(name: &str, subject: &Subject, launch: &Launch) -> Handover {
    let message = message(name, subject, &launch.task);
    match launch.starts_reviewer() {
        true => Handover::Review {
            message: (!launch.task.is_empty()).then_some(message),
        },
        false => Handover::Message(message),
    }
}

fn message(name: &str, subject: &Subject, task: &[String]) -> String {
    let fired = format!("Trigger {name} fired again for {}.", subject.item);
    match task.is_empty() {
        true => fired,
        false => format!("{fired}\n\n{}", task.join(" ")),
    }
}

#[cfg(test)]
mod tests;
