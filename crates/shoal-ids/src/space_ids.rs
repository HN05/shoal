crate::macros::text_id!(SpaceId);

impl SpaceId {
    pub const ROOT: &str = "00000000-0000-0000-0000-000000000000";

    pub const SYSTEM: &str = "00000000-0000-0000-0000-000000000001";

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

    pub fn is_built_in(&self) -> bool {
        Self::BUILT_IN.contains(&self.0.as_str())
    }

    pub fn or_root(space: Option<&Self>) -> Self {
        space.cloned().unwrap_or_else(Self::root)
    }

    pub fn unless_root(self) -> Option<Self> {
        (!self.is_root()).then_some(self)
    }
}

crate::macros::number!(SpaceNumber(u32));
