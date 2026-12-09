use super::{Installation, Installed};

#[derive(Debug, PartialEq)]
pub enum Way {
    Install(Installation),
    Homebrew,
    Manual { why: &'static str },
}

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
