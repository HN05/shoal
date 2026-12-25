use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

use crate::{Conversation, Kind, PostItem, ReviewItem, Reviewed, Selector};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reader {
    pub repository: Option<RepositoryNumber>,
    pub space: Option<SpaceNumber>,
}

impl Reader {
    pub fn read(&self, selector: Selector) -> Selector {
        if let Some(within) = within(selector, |selector| self.read(selector)) {
            return within;
        }
        let given = match selector {
            Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item) => {
                item.repository.is_some() && item.repository == self.repository
            }
            Selector::Thread(item) | Selector::Approval(item) => {
                item.space.is_some() && item.space == self.space
            }
            Selector::Space(_)
            | Selector::Machine(_)
            | Selector::ThisMachine
            | Selector::Repository(_) => false,
            Selector::Alert(_) | Selector::Post(_) | Selector::Review(_) => false,
        };
        match given {
            true => selector.without_owner(),
            false => selector,
        }
    }

    /// The entity that owns the entities of `kind` that `reader` names
    /// without an owner: its repository's or its space's.
    pub fn owner_of(&self, kind: Kind) -> Option<Selector> {
        match kind.owner()? {
            Kind::Repository => self.repository.map(Selector::Repository),
            Kind::Space => self.space.map(Selector::Space),
            _ => None,
        }
    }

    pub fn whole(&self, selector: Selector) -> Selector {
        if let Some(within) = within(selector, |selector| self.whole(selector)) {
            return within;
        }
        match selector {
            Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)
                if item.repository.is_none() =>
            {
                selector.with_owner(self.repository.map(|number| number.get().into()))
            }
            Selector::Thread(item) | Selector::Approval(item) if item.space.is_none() => {
                selector.with_owner(self.space.map(|number| number.get().into()))
            }
            whole => whole,
        }
    }
}

/// The post or review `selector` names, with `read` applied to the
/// entity it follows; none for another kind.
fn within(selector: Selector, read: impl Fn(Selector) -> Selector) -> Option<Selector> {
    Some(match selector {
        Selector::Post(item) => Selector::Post(PostItem {
            conversation: Conversation::of(read(item.conversation.selector()))
                .expect("reading keeps an entity's kind"),
            ..item
        }),
        Selector::Review(item) => Selector::Review(ReviewItem {
            reviewed: match item.reviewed {
                Reviewed::Pr(pr) => {
                    Reviewed::of(read(Selector::Pr(pr))).expect("reading keeps an entity's kind")
                }
                Reviewed::Space(space) => Reviewed::Space(space_of(space, &read)),
            },
            ..item
        }),
        _ => return None,
    })
}

/// The space a review of `space` names: none for the reader's own
/// space once read, and the reader's own space for none once whole.
fn space_of(
    space: Option<SpaceNumber>,
    read: impl Fn(Selector) -> Selector,
) -> Option<SpaceNumber> {
    let own = Selector::Thread(crate::SpaceItem { space, number: 0 });
    match read(own) {
        Selector::Thread(item) => item.space,
        _ => space,
    }
}

#[cfg(test)]
mod tests;
