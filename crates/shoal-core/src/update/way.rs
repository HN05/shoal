//! How an installation comes to run another release: Shoal installs it, or
//! the user does, as `docs/design/distribution.md` decides.
use super::{Installation, Installed};

/// How this installation comes to run another release.
#[derive(Debug, PartialEq)]
pub enum Way {
    /// Shoal installs it over this installation.
    Install(Installation),
    /// The user does, with Homebrew.
    Homebrew,
    /// The user does, with `shoal update`, for `why`.
    Manual { why: &'static str },
}

/// How an `installed` Shoal comes to run another release, with `[machine]
/// auto_update` as `auto_update` sets it, from a `development` build or a
/// release.
pub fn way(auto_update: bool, development: bool, installed: Installed) -> Way {
    match installed {
        Installed::Homebrew => Way::Homebrew,
        Installed::Downloaded(_) if development => Way::Manual {
            why: "this is a development build",
        },
        Installed::Downloaded(_) if !auto_update => Way::Manual {
            why: "[machine] auto_update is off here",
        },
        Installed::Downloaded(installation) => Way::Install(installation),
    }
}

#[cfg(test)]
mod tests;
