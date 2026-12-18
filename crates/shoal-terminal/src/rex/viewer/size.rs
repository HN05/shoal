//! Which viewer's size the block takes. Rex gives the size to the block's owner, so a viewer
//! claims the block before it sends a person's input, and only the owner resizes it.
use shoal_rex::ClientId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Take the block from its owner.
    Claim,
    /// Give the block this viewer's size.
    Resize,
}

const TAKE_OVER: &[Step] = &[Step::Claim, Step::Resize];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sizing {
    /// The block takes this viewer's size.
    Active,
    /// Another client's size applies. This viewer only watches.
    Passive,
}

impl Sizing {
    /// A viewer starts by watching. It takes a block nobody owns, since no other size applies.
    pub(super) fn opened(owner: Option<&ClientId>) -> (Self, &'static [Step]) {
        match owner {
            Some(_) => (Self::Passive, &[]),
            None => (Self::Active, TAKE_OVER),
        }
    }

    /// The person typed, pasted or clicked here, which hands the block to this viewer before
    /// that input reaches the program.
    pub(super) fn typed(&mut self) -> &'static [Step] {
        match std::mem::replace(self, Self::Active) {
            Self::Active => &[],
            Self::Passive => TAKE_OVER,
        }
    }

    /// The block's owner is now `owner`, and this viewer's client is `client`.
    pub(super) fn owner_changed(
        &mut self,
        owner: Option<&ClientId>,
        client: Option<&ClientId>,
    ) -> &'static [Step] {
        match owner {
            Some(owner) if Some(owner) == client => {
                *self = Self::Active;
                &[]
            }
            Some(_) => {
                *self = Self::Passive;
                &[]
            }
            None => {
                *self = Self::Active;
                TAKE_OVER
            }
        }
    }

    pub(super) fn resized(self) -> &'static [Step] {
        match self {
            Self::Active => &[Step::Resize],
            Self::Passive => &[],
        }
    }
}

#[cfg(test)]
mod tests;
