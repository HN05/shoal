//! A start that goes on in the scope its process issued for the space it
//! starts, which the space's agent outlasts its starter's scope with.
use anyhow::Result;

use super::Starting;
use crate::{
    caller::Caller,
    client::{connection::CommandPaths, output::starts::Started},
    following::Display,
    model::Workspace,
    preparation::{FailedSetup, Frontend, Settling},
    report::Report,
};

/// `starting`, whose requests go through `paths` in place of its own.
pub(super) struct InSpace<'a, S> {
    pub(super) starting: &'a S,
    pub(super) paths: &'a CommandPaths,
}

impl<S: Starting> Starting for InSpace<'_, S> {
    fn caller(&self) -> Caller<'_> {
        Caller {
            paths: self.paths,
            ..self.starting.caller()
        }
    }

    fn prepared(&self, workspace: &Workspace, reused: bool) -> Result<()> {
        self.starting.prepared(workspace, reused)
    }

    fn not_integrated(&self) {
        self.starting.not_integrated();
    }
}

impl<S: Starting> Frontend for InSpace<'_, S> {
    fn json(&self) -> bool {
        self.starting.json()
    }

    fn env(&self) -> &crate::env::Environment {
        self.starting.env()
    }

    fn display(&self) -> impl Display {
        self.starting.display()
    }

    fn settle(&self, failed: &FailedSetup<'_>) -> Result<Option<Settling>> {
        self.starting.settle(failed)
    }

    fn unverified(&self, message: String) -> Result<()> {
        self.starting.unverified(message)
    }
}

impl<S: Starting> Report<Started> for InSpace<'_, S> {
    fn report(&self, text: &str, value: Started) -> Result<()> {
        self.starting.report(text, value)
    }

    fn report_json(&self, value: Started) -> Result<()> {
        self.starting.report_json(value)
    }
}
