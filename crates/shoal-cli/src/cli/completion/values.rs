//! Values that Shoal's own types and this machine's settings define, which
//! complete without the daemon.
use std::{collections::BTreeSet, ffi::OsStr};

use clap_complete::engine::CompletionCandidate;

use super::typed::Typed;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fixed {
    Modes,
    /// Agents whose programs are installed.
    Agents,
}

impl Typed {
    pub(super) fn fixed(&self, fixed: Fixed, current: &OsStr) -> Vec<CompletionCandidate> {
        let Some(current) = current.to_str() else {
            return vec![];
        };
        (self.fixed_values(fixed).into_iter())
            .filter(|value| value.starts_with(current))
            .map(CompletionCandidate::new)
            .collect()
    }

    fn fixed_values(&self, fixed: Fixed) -> Vec<String> {
        match fixed {
            Fixed::Modes => (self.settings().modes.iter())
                .map(|mode| mode.as_str().to_owned())
                .collect(),
            Fixed::Agents => self.launchable_agents(),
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
