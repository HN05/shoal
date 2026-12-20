//! The user's instructions that the sources give, which the daemon writes
//! into each AI tool's user instruction file, as `docs/design/modes.md`
//! describes.
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
};

use shoal_core::{ai::InstructionsFile, config::Effective};
use shoal_daemon_base::log;
use shoal_protocol::agent::Agent;

use crate::{Skills, alerts};

pub(crate) use pass::Conflict;

mod assemble;
pub(crate) mod listing;
mod pass;
mod read;
mod section;
mod supply;

/// Which files a pass covers, and so which problems it can tell are gone.
#[derive(Clone, PartialEq, Eq)]
enum Scope {
    Everywhere,
    /// The file this tool launches with, and the tools whose files resolve
    /// to it.
    Launch(String),
}

impl Skills {
    pub(crate) async fn write_instructions_everywhere(&self) {
        let written = self.config.current().resolve(&Default::default());
        let written = written.and_then(|settings| {
            let files = shoal_core::instructions::files(&settings, &self.environment, &self.home)?;
            Ok((files, shoal_core::instructions::lineages(&settings)))
        });
        match written {
            Ok((files, lineages)) => {
                (self.write_instructions(files, lineages, Scope::Everywhere)).await;
            }
            Err(error) => log!("instructions: {error:#}"),
        }
    }

    /// Writes the file that `agent` reads when it launches under `settings`
    /// with `environment`, with the sections of every tool whose file
    /// resolves to the same one.
    pub(crate) async fn write_launch_instructions(
        &self,
        agent: &Agent,
        settings: &Effective,
        environment: &BTreeMap<String, OsString>,
    ) {
        let home = &self.home;
        let files = self.config.current().resolve(&Default::default());
        let files = files.and_then(|machine| {
            let mut files = shoal_core::instructions::files(&machine, &self.environment, home)?;
            files.remove(agent.name());
            let launched =
                shoal_core::instructions::launch_file(settings, agent, environment, home)?;
            files.extend(launched.map(|file| (agent.name().to_owned(), file)));
            Ok(files)
        });
        match files {
            Ok(files) => {
                let lineages = shoal_core::instructions::lineages(settings);
                let scope = Scope::Launch(agent.name().to_owned());
                (self.write_instructions(files, lineages, scope)).await;
            }
            Err(error) => log!("instructions for {agent}: {error:#}"),
        }
    }

    async fn write_instructions(
        &self,
        files: BTreeMap<String, InstructionsFile>,
        lineages: BTreeMap<String, Vec<String>>,
        scope: Scope,
    ) {
        let Some(sources) = self.enabled_sources() else {
            return;
        };
        let _pass = self.passes.lock().await;
        let (clones, reach) = (self.clones.clone(), self.reach.clone());
        let launched = match &scope {
            Scope::Everywhere => None,
            Scope::Launch(tool) => Some(tool.clone()),
        };
        let written = tokio::task::spawn_blocking(move || {
            let gathered = supply::gather(&sources, &clones, &lineages);
            let outcome = pass::write(files, &gathered.supplied, &reach, launched.as_deref());
            (gathered, outcome)
        });
        let (gathered, outcome) = match written.await {
            Ok(written) => written,
            Err(error) => {
                log!("instructions: {error}");
                return;
            }
        };
        for (source, error) in gathered.reads {
            let new = (self.lock_statuses().source(&source).instructions).record(error.clone());
            if let (true, Some(error)) = (new, error) {
                self.notify(alerts::instructions_unread(&source, &error))
                    .await;
            }
        }
        let problems = problems(&gathered.supplied, &outcome);
        let new = self
            .lock_statuses()
            .new_instruction_problems(problems, scope == Scope::Everywhere);
        for message in new {
            self.notify(alerts::instructions_problem(message)).await;
        }
    }
}

fn problems(supplied: &[supply::Supplied], outcome: &pass::Outcome) -> BTreeSet<String> {
    let mut problems = BTreeSet::new();
    for source in supplied {
        let cycles = source.assembly.iter().flat_map(|assembly| &assembly.cycles);
        problems.extend(cycles.map(|cycle| alerts::cycle(&source.source, cycle)));
    }
    problems.extend(outcome.conflicts.iter().map(alerts::conflict));
    let failures = outcome.failures.iter();
    problems.extend(failures.map(|(file, error)| alerts::unwritten(file, error)));
    problems
}

#[cfg(test)]
mod tests;
