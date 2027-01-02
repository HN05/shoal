use shoal_selectors::Selector;
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use super::{selection::Selection, target::Target};
use crate::cli::commands::space_selection::on_machine;
use crate::client::output::agents::{PendingAgent, Restarted, RestartedAgent, Skipped};
use crate::{
    cli::{
        args::sessions::RestartArgs,
        context::CommandContext,
        output::{Palette, Style},
        ui,
    },
    model::{AgentRestart, RestartAnswer, RestartOutcome, RestartWait},
    sessions::{Origin, OriginExt as _},
    terminal,
};

pub(super) struct Progress<'a> {
    ctx: &'a CommandContext<RestartArgs>,
    report: ui::Report<RestartedAgent>,
    pending: Vec<PendingAgent>,
    skipped: Vec<Skipped>,
    position: usize,
    total: usize,
    places: HashMap<SpaceId, Vec<Origin>>,
    /// Whether to report a space where no agent of the filter runs.
    report_absent: bool,
    asked: &'a AgentRestart,
}

impl<'a> Progress<'a> {
    pub(super) fn new(
        ctx: &'a CommandContext<RestartArgs>,
        total: usize,
        selection: &Selection,
        asked: &'a AgentRestart,
    ) -> Self {
        Self {
            ctx,
            report: ui::Report::new("restart"),
            pending: Vec::new(),
            skipped: Vec::new(),
            position: 0,
            total,
            places: selection.places.clone(),
            report_absent: selection.named,
            asked,
        }
    }

    fn next(&mut self) -> String {
        self.position += 1;
        format!("({}/{})", self.position, self.total)
    }

    pub(super) fn skipped(&mut self, skipped: Skipped) {
        let place = self.next();
        if !self.ctx.json {
            let space = on_machine(&skipped.space, skipped.machine.as_deref());
            let message = format!("Skipped {space} {place}: {}", skipped.reason);
            outln!("{}", Palette::stdout(false).paint(Style::Warning, &message));
        }
        self.skipped.push(skipped);
    }

    pub(super) fn ended(&mut self, space: &Target, answer: Result<RestartAnswer>) {
        let (name, shown, machine) = (&space.name, space.shown(), space.machine_name());
        let (outcome, superseded) = match answer {
            Ok(answer) => (Ok(answer.outcome), answer.superseded),
            Err(error) => (Err(error), None),
        };
        let replaced = (superseded.as_ref())
            .map(|superseded| format!("\n  {}", replaced(superseded)))
            .unwrap_or_default();
        match outcome {
            Ok(RestartOutcome::Restarted { agent, place }) => {
                let position = self.next();
                let before = self.places.get(&space.id).map_or(&[][..], Vec::as_slice);
                let line = restarted((name, &shown), &position, before, place.as_ref());
                let line = format!("{line}{replaced}");
                let restarted = RestartedAgent {
                    space: name.clone(),
                    agent: Some(agent),
                    machine,
                    place,
                    superseded,
                };
                self.report.done(self.ctx, &line, restarted);
            }
            Ok(RestartOutcome::Waits { agent, waits }) => {
                let position = self.next();
                if !self.ctx.json {
                    outln!(
                        "Pending {shown} {position}: {}{replaced}",
                        waiting(&waits, self.asked, space.number)
                    );
                }
                let space = name.clone();
                self.pending.push(PendingAgent {
                    space,
                    agent,
                    machine,
                    waits,
                    superseded,
                });
            }
            Ok(RestartOutcome::Absent { .. }) if !self.report_absent => self.total -= 1,
            Ok(
                RestartOutcome::Skipped { agent, reason }
                | RestartOutcome::Absent { agent, reason },
            ) => self.skipped(Skipped {
                space: name.clone(),
                agent,
                machine,
                reason,
            }),
            Err(error) => {
                let message = format!("Failed {shown} {}: {error:#}", self.next());
                self.report
                    .failed_saying(self.ctx, &message, &shown, &error);
            }
        }
    }

    /// The daemon goes on with the restarts it was asked for; exit 130.
    pub(super) fn interrupted(self) -> Result<i32> {
        if !self.ctx.json {
            eprintln!("Interrupted; the daemon goes on with the restarts it was asked for");
        }
        self.report(true)?;
        Ok(130)
    }

    /// Print the JSON object, exiting 1 when any restart failed.
    pub(super) fn finish(self) -> Result<i32> {
        self.report(false)
    }

    fn report(self, interrupted: bool) -> Result<i32> {
        let (pending, skipped) = (self.pending, self.skipped);
        self.report
            .finish(self.ctx, "", |restarted, failed| Restarted {
                restarted,
                pending,
                failed,
                skipped,
                interrupted,
            })
    }
}

fn restarted(
    (name, shown): (&str, &str),
    position: &str,
    before: &[Origin],
    place: Option<&Origin>,
) -> String {
    let moved = place
        .filter(|place| !before.iter().any(|before| before.same_place(place)))
        .and_then(|place| terminal::background_place(place, name));
    match moved {
        Some(place) => format!("Restarted {shown} {position} {place}"),
        None => format!("Restarted {shown} {position}"),
    }
}

fn waiting(waits: &RestartWait, restart: &AgentRestart, number: SpaceNumber) -> String {
    let number = Selector::from(number);
    let restarts = starting(restart);
    match waits {
        RestartWait::Turn => format!(
            "{restarts} once its turn ends; shoal restart {number} --now replaces this restart and interrupts the turn, shoal restart {number} --cancel cancels it"
        ),
        RestartWait::Line => format!(
            "{restarts} in turn with the other sequential restarts; shoal restart {number} --cancel cancels it"
        ),
        RestartWait::Processes { issue } => format!(
            "{restarts} once its remaining processes exit: {issue}; shoal stop {number} cancels the restart"
        ),
    }
}

fn starting(restart: &AgentRestart) -> &'static str {
    match (restart.fresh, restart.prompt.is_some()) {
        (false, false) => "restarts",
        (false, true) => "restarts with the prompt",
        (true, false) => "starts a new session",
        (true, true) => "starts a new session with the prompt",
    }
}

/// The options that went with the restart. Its permissions carry over.
fn replaced(superseded: &AgentRestart) -> String {
    let AgentRestart {
        now,
        fresh,
        prompt,
        in_place,
        sequential,
        change: _,
    } = superseded;
    let flags = [
        (*now, "--now"),
        (*fresh, "--fresh"),
        (*in_place, "--in-place"),
        (*sequential, "--sequential"),
    ];
    let options: Vec<String> = (flags.into_iter())
        .filter(|(given, _)| *given)
        .map(|(_, flag)| flag.to_owned())
        .chain(prompt.as_ref().map(|prompt| format!("--prompt {prompt:?}")))
        .collect();
    match options.is_empty() {
        true => "Replaced the pending restart".into(),
        false => format!("Replaced the pending restart with {}", options.join(" ")),
    }
}

#[cfg(test)]
mod tests;
