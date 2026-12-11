use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

use crate::Selector;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reader {
    pub repository: Option<RepositoryNumber>,
    pub space: Option<SpaceNumber>,
}

impl Reader {
    pub fn read(&self, selector: Selector) -> Selector {
        let given = match selector {
            Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item) => {
                item.repository.is_some() && item.repository == self.repository
            }
            Selector::Thread(item) | Selector::Approval(item) => {
                item.space.is_some() && item.space == self.space
            }
            Selector::Space(_) | Selector::Machine(_) | Selector::Repository(_) => false,
            Selector::Alert(_) => false,
        };
        match given {
            true => selector.without_owner(),
            false => selector,
        }
    }

    /// The whole selector of `selector`, which this reader reads: with the
    /// owner its context gives where it names none.
    pub fn whole(&self, selector: Selector) -> Selector {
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

#[cfg(test)]
mod tests;
