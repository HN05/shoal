//! Values that Shoal's own types and this machine's settings define, which
//! complete without the daemon.
use std::{collections::BTreeSet, ffi::OsStr};

use clap_complete::engine::CompletionCandidate;

use super::typed::Typed;
use crate::{
    ai,
    config::permissions::{PermissionChange, PermissionKey},
    forge::items::reaction::allowed::AllowedReactions,
};
use shoal_protocol::surfaces::Surface;
use shoal_schedule::priority::Priority;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fixed {
    Modes,
    /// Agents whose programs are installed.
    Agents,
    /// Priority's names, not the numbers it also takes.
    Priorities,
    /// The reasoning efforts of the typed agent's tool.
    Efforts,
    /// `KEY=VALUE` permission assignments, with `KEY=mode`, which drops a
    /// value given before, where `drops`.
    Permissions {
        drops: bool,
    },
    ConfigKeys,
    /// `config set`'s `KEY VALUE` pairs, which complete only their keys.
    ConfigAssignments,
    Reactions,
    GitProfiles,
    Secrets,
    SimulatorProfiles,
    /// The demos config defines, which `demo start` starts by name.
    Demos,
    Triggers,
    /// The choices `send --choice` offers, by number, which `--recommend`
    /// names.
    Choices,
}

impl Typed {
    pub(super) fn fixed(&self, fixed: Fixed, current: &OsStr) -> Vec<CompletionCandidate> {
        let Some(current) = current.to_str() else {
            return vec![];
        };
        let candidates = match fixed {
            Fixed::Choices => choice_candidates(&self.choices),
            fixed => (self.fixed_values(fixed, current).into_iter())
                .map(CompletionCandidate::new)
                .collect(),
        };
        (candidates.into_iter())
            .filter(|candidate| {
                (candidate.get_value().to_str()).is_some_and(|value| value.starts_with(current))
            })
            .collect()
    }

    fn fixed_values(&self, fixed: Fixed, current: &str) -> Vec<String> {
        let owned = |values: Vec<&str>| values.into_iter().map(str::to_owned).collect();
        match fixed {
            Fixed::Modes => (self.settings().modes.iter())
                .map(|mode| mode.as_str().to_owned())
                .collect(),
            Fixed::Agents => self.launchable_agents(),
            Fixed::Priorities => Priority::names().map(str::to_owned).collect(),
            Fixed::Efforts => owned(ai::efforts(self.agent.as_deref())),
            Fixed::Permissions { drops } => permission_assignments(current, drops),
            Fixed::ConfigAssignments if self.completes_second_of_pair("assignments") => vec![],
            Fixed::ConfigKeys | Fixed::ConfigAssignments => self.settings().config_keys.clone(),
            Fixed::Reactions => AllowedReactions::github(true).names,
            Fixed::GitProfiles => self.settings().names.git_profiles.clone(),
            Fixed::Secrets => self.settings().names.secrets.clone(),
            Fixed::SimulatorProfiles => self.settings().names.simulator_profiles.clone(),
            Fixed::Demos => self.settings().names.demos.clone(),
            Fixed::Triggers => self.settings().names.triggers.clone(),
            Fixed::Choices => vec![],
        }
    }

    /// The agents whose programs are on the inherited `PATH`, once each and
    /// in order.
    fn launchable_agents(&self) -> Vec<String> {
        let search_path = self.env.path();
        (self.settings().agents.iter())
            .filter(|agent| self.launchable(agent, search_path))
            .map(|agent| agent.name().to_owned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

/// Each of `choices` by its number, from 1, described by its text: a
/// number needs no quoting in the shell, where a choice's text may. A
/// number that an earlier choice's text spells marks that choice, so it
/// is left out.
pub(super) fn choice_candidates(choices: &[String]) -> Vec<CompletionCandidate> {
    (choices.iter().zip(1..))
        .filter(|(_, number)| Surface::marked_choice(choices, &number.to_string()) == Some(*number))
        .map(|(choice, number): (&String, usize)| {
            CompletionCandidate::new(number.to_string()).help(Some(choice.clone().into()))
        })
        .collect()
}

/// The `--permission` assignments that continue `current`: `KEY=` for each
/// key it may still name, and once it names one key, that key's `KEY=VALUE`
/// pairs, `KEY=mode` among them where `drops`. No single candidate thus ends
/// in `=`, which a shell would follow with a space.
pub(super) fn permission_assignments(current: &str, drops: bool) -> Vec<String> {
    let keys: Vec<PermissionKey> = (PermissionKey::ALL.iter().copied())
        .filter(|key| key.as_str().starts_with(current))
        .collect();
    let named = match (current.split_once('='), keys.as_slice()) {
        (Some((typed, _)), _) => {
            (PermissionKey::ALL.iter().copied()).find(|key| key.as_str() == typed)
        }
        (None, [key]) => Some(*key),
        (None, _) => None,
    };
    match named {
        Some(key) => {
            let values = match drops {
                true => PermissionChange::values(key),
                false => key.values(),
            };
            (values.into_iter())
                .map(|value| format!("{key}={value}"))
                .collect()
        }
        None => keys.iter().map(|key| format!("{key}=")).collect(),
    }
}
