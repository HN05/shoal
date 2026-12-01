crate::macros::text_id!(
    /// The ID of a workspace or chat. It is never a name or a selector's
    /// text, which name a space only until the daemon resolves them.
    SpaceId
);

impl SpaceId {
    /// The ID of space 0, the root of the space tree, which stands for the
    /// user. Every machine records it under this ID.
    pub const ROOT: &str = "00000000-0000-0000-0000-000000000000";

    pub fn root() -> Self {
        Self(Self::ROOT.to_owned())
    }

    pub fn is_root(&self) -> bool {
        self.0 == Self::ROOT
    }

    /// The party `space` names, where none stands for the user: space 0.
    pub fn or_root(space: Option<&Self>) -> Self {
        space.cloned().unwrap_or_else(Self::root)
    }

    /// This party as a space other than space 0; none for the user.
    pub fn unless_root(self) -> Option<Self> {
        (!self.is_root()).then_some(self)
    }
}

crate::macros::number!(
    /// The number of a workspace or chat, unique among the spaces that
    /// exist and freed when one goes. Space 0, the root, holds 0, which
    /// stands for none where a number is optional.
    SpaceNumber(u32)
);
