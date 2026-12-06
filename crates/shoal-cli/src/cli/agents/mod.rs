//! The CLI's side of the agents Shoal launches: the names help and
//! completion offer.

use crate::{
    agents::{ADDED, Added},
    cli::args::space::DesktopApp,
};
use shoal_workers::launch::desktop::{self, App};

pub(in crate::cli) use crate::agents::{installed, names};

/// Agent names Shoal knows without configuration, for help and completion.
pub(in crate::cli) fn builtin_names() -> Vec<String> {
    let mut names: Vec<String> = crate::ai::PROVIDERS
        .iter()
        .map(|provider| provider.name.to_owned())
        .collect();
    for Added { name, .. } in ADDED {
        if !names.iter().any(|known| known == name) {
            names.push((*name).to_owned());
        }
    }
    names
}

pub(in crate::cli) fn app(name: DesktopApp) -> &'static App {
    match name {
        DesktopApp::Claude => &desktop::CLAUDE,
        DesktopApp::Codex => &desktop::CODEX_APP,
        DesktopApp::T3 => &desktop::T3,
    }
}

#[cfg(test)]
mod tests;
