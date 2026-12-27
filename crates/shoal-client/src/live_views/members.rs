use anyhow::Result;
use serde_json::Value;
use shoal_protocol::entities::Entity;
use shoal_protocol::following::left;
use shoal_selectors::Selector;

use crate::output::view::{EntityView, LiveChange, Views};

/// The entities a live view shows, to tell what a later read of it changes.
#[derive(Debug, Default)]
pub(super) struct Members {
    members: Vec<Member>,
    partial: Vec<String>,
}

#[derive(Debug, Clone)]
struct Member {
    selector: Option<Selector>,
    entity: Entity,
    /// All that it shows, as JSON.
    shown: Value,
    /// The sources that listed only part of their members when one last
    /// listed it.
    partial: Vec<String>,
}

impl Member {
    fn of(view: &EntityView, partial: &[String]) -> Result<Self> {
        Ok(Self {
            selector: view.selector,
            entity: view.entity.clone(),
            shown: serde_json::to_value(view)?,
            partial: partial.to_vec(),
        })
    }
}

impl Members {
    pub fn of(views: &Views) -> Result<Self> {
        let member = |view| Member::of(view, &views.partial);
        Ok(Self {
            members: views.views.iter().map(member).collect::<Result<_>>()?,
            partial: views.partial.clone(),
        })
    }

    /// Keep every member while the paths cannot be read, which `why` says.
    pub fn unread(&mut self, why: String) -> Vec<LiveChange> {
        self.sources(vec![why])
    }

    fn sources(&mut self, partial: Vec<String>) -> Vec<LiveChange> {
        if partial == self.partial {
            return Vec::new();
        }
        self.partial = partial.clone();
        vec![LiveChange::Partial { partial }]
    }

    /// Take what the paths reach now, and give what differs, in the order
    /// to apply it. A source that cannot be read removes nothing.
    pub fn advance(&mut self, views: Views) -> Result<Vec<LiveChange>> {
        let mut changes = self.sources(views.partial.clone());
        let sources = views.partial;
        let listed = (views.views.into_iter()).map(|view| Listed::of(view, &sources));
        let listed = listed.collect::<Result<Vec<_>>>()?;
        let held = (self.members.iter()).map(|held| (&held.entity, held.partial.as_slice()));
        let is_listed = |entity: &Entity| listed.iter().any(|now| now.member.entity.is(entity));
        let gone: Vec<Entity> = left(held, is_listed, &sources)
            .into_iter()
            .cloned()
            .collect();
        let (gone, kept) = (std::mem::take(&mut self.members).into_iter())
            .partition::<Vec<_>, _>(|held| gone.iter().any(|gone| gone.is(&held.entity)));
        changes.extend(gone.into_iter().map(|member| LiveChange::Removed {
            selector: member.selector,
            entity: member.entity,
        }));
        let now = with_unlisted(listed, &kept);
        self.members = now.iter().map(|now| now.member.clone()).collect();
        changes.extend(placements(now, kept));
        Ok(changes)
    }
}

/// An entity in its new place.
struct Listed {
    member: Member,
    /// None while the source that listed it does not answer.
    view: Option<Box<EntityView>>,
}

impl Listed {
    fn of(view: EntityView, partial: &[String]) -> Result<Self> {
        Ok(Self {
            member: Member::of(&view, partial)?,
            view: Some(Box::new(view)),
        })
    }
}

/// `listed` with each of `kept` that it lacks, behind the one that it
/// followed before.
fn with_unlisted(mut listed: Vec<Listed>, kept: &[Member]) -> Vec<Listed> {
    let mut next = 0;
    for held in kept {
        let place = |now: &Listed| now.member.entity.is(&held.entity);
        let index = listed.iter().position(place).unwrap_or_else(|| {
            let member = held.clone();
            listed.insert(next, Listed { member, view: None });
            next
        });
        next = index + 1;
    }
    listed
}

/// The changes that turn `before` into `now`, which has all of it.
fn placements(now: Vec<Listed>, mut before: Vec<Member>) -> Vec<LiveChange> {
    let mut changes = Vec::new();
    for (index, Listed { member, view }) in now.into_iter().enumerate() {
        // `before` keeps what the earlier places have not taken.
        let from = (before.iter()).position(|held| held.entity.is(&member.entity));
        let held = from.map(|from| before.remove(from));
        if from.is_some_and(|from| from > 0) {
            changes.push(LiveChange::Moved {
                selector: member.selector,
                entity: member.entity,
                index,
            });
        }
        match (held, view) {
            (None, Some(view)) => changes.push(LiveChange::Added { index, view }),
            (Some(held), Some(view)) if held.shown != member.shown => {
                changes.push(LiveChange::Changed { view });
            }
            _ => {}
        }
    }
    changes
}

#[cfg(test)]
mod tests;
