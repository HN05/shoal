use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;

use crate::{Conversation, Entities, Kind, Path, Query, Reviewed, Selector};

/// The entity whose number a selector starts with, such as the repository
/// of `r12/pr42/post3`. Its number may change or name another entity
/// later, while the numbers below it stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Root {
    Space(SpaceNumber),
    Machine(MemberNumber),
    ThisMachine,
    Repository(RepositoryNumber),
    Alert(u64),
}

impl Root {
    fn number(self) -> u64 {
        match self {
            Self::Space(number) => number.get().into(),
            Self::Machine(number) => number.get().into(),
            Self::ThisMachine => 0,
            Self::Repository(number) => number.get().into(),
            Self::Alert(number) => number,
        }
    }
}

impl From<Root> for Selector {
    fn from(root: Root) -> Self {
        match root {
            Root::Space(number) => Self::Space(number),
            Root::Machine(number) => Self::Machine(number),
            Root::ThisMachine => Self::ThisMachine,
            Root::Repository(number) => Self::Repository(number),
            Root::Alert(number) => Self::Alert(number),
        }
    }
}

impl Selector {
    /// None where it leaves out the owner its number starts with.
    pub fn root(self) -> Option<Root> {
        match self {
            Self::Space(number) => Some(Root::Space(number)),
            Self::Machine(number) => Some(Root::Machine(number)),
            Self::ThisMachine => Some(Root::ThisMachine),
            Self::Repository(number) => Some(Root::Repository(number)),
            Self::Alert(number) => Some(Root::Alert(number)),
            Self::Issue(item) | Self::Pr(item) | Self::Ci(item) => {
                item.repository.map(Root::Repository)
            }
            Self::Thread(item) | Self::Approval(item) => item.space.map(Root::Space),
            Self::Post(item) => item.conversation.selector().root(),
            Self::Review(item) => item.reviewed.selector()?.root(),
        }
    }

    /// It with `root` in place of the entity it starts from; none for a
    /// root of another kind.
    pub fn rooted(self, root: Root) -> Option<Self> {
        let rooted = match self {
            Self::Post(item) => Self::Post(crate::PostItem {
                conversation: Conversation::of(item.conversation.selector().rooted(root)?)?,
                ..item
            }),
            Self::Review(item) => Self::Review(crate::ReviewItem {
                reviewed: Reviewed::of(item.reviewed.selector()?.rooted(root)?)?,
                ..item
            }),
            _ => match (self.kind().owner(), root) {
                (None, root) => Self::from(root),
                (Some(Kind::Repository), Root::Repository(_))
                | (Some(Kind::Space), Root::Space(_)) => self.with_owner(Some(root.number())),
                _ => return None,
            },
        };
        (rooted.kind() == self.kind()).then_some(rooted)
    }
}

impl Path {
    /// The entity its entities start from; none for a set of every entity
    /// of a kind, or a current entity.
    pub fn root(&self) -> Option<Root> {
        match &self.entities {
            Entities::Query(Query::One(selector)) => selector.root(),
            Entities::Query(Query::Set(set)) => set.from()?.root(),
            Entities::Current(_) | Entities::Acting => None,
        }
    }

    /// It with `root` in place of the entity it starts from; none for a
    /// root of another kind.
    pub fn rooted(&self, root: Root) -> Option<Self> {
        let query = match &self.entities {
            Entities::Query(Query::One(selector)) => Query::One(selector.rooted(root)?),
            Entities::Query(Query::Set(set)) => Query::Set(set.starting(set.from()?.rooted(root)?)),
            Entities::Current(_) | Entities::Acting => return None,
        };
        Some(Self {
            entities: Entities::Query(query),
            member: self.member.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
