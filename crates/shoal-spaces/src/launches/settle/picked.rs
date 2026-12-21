use shoal_protocol::launches::{ItemChoice, Launch};

use crate::forge::items::link::ItemKind;

pub(super) fn picked_item(launch: &Launch) -> Option<Picked> {
    let picks = |choice: &Option<ItemChoice>| *choice == Some(ItemChoice::Pick);
    if picks(&launch.issue) {
        Some(Picked::Item(ItemKind::Issue))
    } else if picks(&launch.pr) {
        Some(Picked::Item(ItemKind::Pr))
    } else {
        picks(&launch.ci).then_some(Picked::Run)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Picked {
    Item(ItemKind),
    Run,
}

impl Picked {
    pub(super) fn unpicked(self) -> anyhow::Error {
        let (what, flag) = match self {
            Self::Item(ItemKind::Pr) => ("pr", "--pr <PR>"),
            Self::Item(_) => ("issue", "--issue <ISSUE>"),
            Self::Run => ("ci", "--ci <RUN>"),
        };
        anyhow::anyhow!("missing {what}; pass {flag} in non-interactive mode")
    }

    pub(super) fn without_repository(self) -> anyhow::Error {
        let noun = match self {
            Self::Item(ItemKind::Pr) => "pull requests",
            Self::Item(_) => "issues",
            Self::Run => "CI runs",
        };
        anyhow::anyhow!("name the repository whose {noun} to pick from")
    }
}

#[cfg(test)]
mod tests;
