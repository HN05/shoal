crate::macros::text_id!(
    /// The ID of a workspace or chat. It is never a name or a selector's
    /// text, which name a space only until the daemon resolves them.
    SpaceId
);

impl SpaceId {
    /// The ID of space 0, the root of the space tree, which stands for the
    /// user. Every machine records it under this ID.
    pub const ROOT: &str = "00000000-0000-0000-0000-000000000000";

    /// The ID of the system space, below space 0, which holds the work the
    /// machine starts by itself. Every machine records it under this ID.
    pub const SYSTEM: &str = "00000000-0000-0000-0000-000000000001";

    /// The spaces Shoal records itself on every machine, which no command
    /// takes as a space.
    pub const BUILT_IN: [&str; 2] = [Self::ROOT, Self::SYSTEM];

    pub fn root() -> Self {
        Self(Self::ROOT.to_owned())
    }

    pub fn system() -> Self {
        Self(Self::SYSTEM.to_owned())
    }

    pub fn is_root(&self) -> bool {
        self.0 == Self::ROOT
    }

    pub fn is_system(&self) -> bool {
        self.0 == Self::SYSTEM
    }

    /// Whether it is one of the [`Self::BUILT_IN`] spaces.
    pub fn is_built_in(&self) -> bool {
        Self::BUILT_IN.contains(&self.0.as_str())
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
